//! Which album a song is on, and what genre it is. Songs from YouTube come
//! without the first and with "Music" for the second, so Apple's public music
//! catalogue is asked; it is sent the song's name and artist. What the
//! listener typed in, or deleted, counts more than anything found there.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::library::models::{same_name, Track};
use crate::lyrics::{bracket_contents, clean_song, is_version, normalize, search_candidates};
use crate::{lang, persist};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Album,
    Genre,
}

/// A song's album and genre as they are shown; empty if it has none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names {
    pub album: String,
    pub genre: String,
    /// Link to the album's cover, if the catalogue has the album.
    pub art: String,
    /// What to ask the catalogue, unless it was asked before.
    pub ask: Option<Question>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    artist: String,
    title: String,
    /// The title's other spellings, as in "ルル (RuLe)".
    also: Vec<String>,
    /// "Live", "Remix" and such: another recording than the album's.
    version: Vec<String>,
    /// The album its file names: a hint at which of several it is.
    album: String,
    secs: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Answer {
    /// Empty if the song only came out by itself, or isn't in the catalogue.
    album: String,
    genre: String,
    art: String,
    /// The album its file named then.
    said: String,
    /// When it was asked, in days since 1970.
    day: u64,
}

/// What YouTube files videos under, none of which says what a song is like.
const CATEGORIES: [&str; 18] = [
    "Autos & Vehicles", "Comedy", "Education", "Entertainment", "Film & Animation", "Gaming", "Howto & Style", "Movies", "Music", "News & Politics",
    "Nonprofits & Activism", "People & Blogs", "Pets & Animals", "Science & Technology", "Shows", "Sports", "Trailers", "Travel & Events",
];

// ── What a song is shown with ─────────────────────────────────────────────────

/// The album and genre of a song whose title and artist are these, without
/// the clutter of a YouTube title.
pub fn names(track: &Track, title: &str, artist: &str) -> Names {
    let own = persist::get(|db| (db.own_albums.contains(&track.path), db.own_genres.contains(&track.path)));
    let mut names = said(track, title, own);
    let asks = !own.0 && (track.yt_id.is_some() || names.album.is_empty()) || !own.1 && names.genre.is_empty();
    if asks && crate::config::get().look_up {
        if let Some(q) = Question::about(track, title, artist, &names.album) {
            let answer = known(|all| all.get(&q.key()).cloned());
            // Songs often are on an album later.
            if answer.as_ref().is_none_or(|a| a.album.is_empty() && today() >= a.day + 30) {
                names.ask = Some(q);
            }
            if let Some(a) = answer {
                names.take(a, track.yt_id.is_some(), own);
            }
        }
    }
    persist::get(|db| {
        if db.deleted_albums.iter().any(|d| same_name(d, &names.album)) {
            names.album.clear();
            names.art.clear();
        }
        if db.deleted_genres.iter().any(|d| same_name(d, &names.genre)) {
            names.genre.clear();
        }
    });
    names
}

/// What the file itself says. `own`: the listener typed the album, the genre.
fn said(track: &Track, title: &str, own: (bool, bool)) -> Names {
    let mut names = Names { album: track.album.trim().into(), genre: track.genre.trim().into(), ..Names::default() };
    if track.yt_id.is_some() {
        // YouTube calls a song that came out by itself an album.
        if !own.0 && normalize(&names.album) == normalize(title) {
            names.album.clear();
        }
        if !own.1 && CATEGORIES.contains(&names.genre.as_str()) {
            names.genre.clear();
        }
    }
    names
}

impl Names {
    /// Adds what the catalogue says to what the file says.
    fn take(&mut self, found: Answer, youtube: bool, own: (bool, bool)) {
        // The song was asked about when its file, or another one of it, named
        // another album: that says nothing about this one.
        let other = !self.album.is_empty() && self.album != found.said;
        if !own.0 && !other && (youtube || self.album.is_empty()) {
            (self.album, self.art) = (found.album, found.art);
        }
        if !own.1 && self.genre.is_empty() {
            self.genre = found.genre;
        }
    }
}

/// Deletes an album or genre. Its songs stay, and have none from now on.
pub fn delete(kind: Kind, name: &str) {
    persist::write(|db| match kind {
        Kind::Album => db.deleted_albums.push(name.into()),
        Kind::Genre => db.deleted_genres.push(name.into()),
    });
}

/// The names of all that were deleted.
pub fn deleted() -> Vec<String> {
    persist::get(|db| [&db.deleted_albums[..], &db.deleted_genres].concat())
}

pub fn bring_back_deleted() {
    persist::write(|db| {
        db.deleted_albums.clear();
        db.deleted_genres.clear();
    });
}

/// The listener typed in the album or genre of these songs (or emptied it):
/// that is what they have, whatever the catalogue says. A deleted one is back.
pub fn typed(kind: Kind, name: &str, songs: impl IntoIterator<Item = PathBuf>) {
    persist::write(|db| {
        let (own, deleted) = match kind {
            Kind::Album => (&mut db.own_albums, &mut db.deleted_albums),
            Kind::Genre => (&mut db.own_genres, &mut db.deleted_genres),
        };
        own.extend(songs);
        deleted.retain(|d| !same_name(d, name));
    });
}

// ── Answers ───────────────────────────────────────────────────────────────────

/// All answers so far, kept on disk.
fn known<R>(f: impl FnOnce(&mut HashMap<String, Answer>) -> R) -> R {
    static KNOWN: Mutex<Option<HashMap<String, Answer>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap();
    f(known.get_or_insert_with(|| std::fs::read_to_string(answers_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()))
}

fn answers_path() -> PathBuf {
    crate::system::cache_dir().join("albums.json")
}

pub fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400)
}

/// Asks about these songs, one after the other, and remembers the answers:
/// from then on `names` has them.
pub async fn look_up(songs: Vec<Question>) -> Result<(), String> {
    let mut answers = Vec::new();
    let mut failed = Ok(());
    for q in songs {
        match ask(&q).await {
            Ok((answer, foreign)) => answers.push((q.key(), answer, foreign)),
            // One that fails doesn't keep the others waiting.
            Err(e) => failed = Err(e),
        }
    }
    if answers.is_empty() {
        return failed;
    }
    // Japan's catalogue says 狂言, the American one Kyougen.
    let ids: Vec<String> = answers.iter().filter_map(|(_, _, id)| id.map(|id| id.to_string())).collect();
    if !ids.is_empty() {
        let english = get("lookup", &[("id", &ids.join(",")), ("country", "US"), ("lang", "en_us")], false).await?;
        for (_, answer, id) in &mut answers {
            if let Some(e) = english.iter().find(|e| Some(e.track_id) == *id) {
                answer.genre.clone_from(&e.primary_genre_name);
                if !answer.art.is_empty() {
                    answer.album = e.album();
                }
            }
        }
    }
    let text = known(|all| {
        all.extend(answers.into_iter().map(|(key, answer, _)| (key, answer)));
        serde_json::to_string(all)
    });
    if let Ok(text) = text {
        persist::write_later(answers_path(), text);
    }
    Ok(())
}

/// The answer, and the song's number in the catalogue if its album still
/// needs its English name.
async fn ask(q: &Question) -> Result<(Answer, Option<u64>), String> {
    let mut by_artist = Vec::new();
    for country in q.countries() {
        let found = search(&format!("{} {}", q.artist, q.title), "", country, false).await?;
        if let Some(e) = q.pick(&found) {
            return Ok((q.answer(e), (*country != "US").then_some(e.track_id)));
        }
        by_artist.extend(found);
    }
    // Not there, like many songs somebody else made first: then the genre is
    // what the artist usually makes.
    let mut genre = usual_genre(&q.artist, &by_artist);
    if genre.is_none() {
        genre = usual_genre(&q.artist, &search(&q.artist, "artistTerm", q.countries()[0], false).await?);
    }
    Ok((q.without_album(genre.unwrap_or_default()), None))
}

async fn search(term: &str, attribute: &str, country: &str, soon: bool) -> Result<Vec<Entry>, String> {
    get("search", &[("term", term), ("entity", "song"), ("attribute", attribute), ("limit", "50"), ("country", country), ("lang", "en_us")], soon).await
}

/// The number of an artist, and whose catalogue they are in under it: that of
/// the first of these songs that is found.
pub async fn artist(name: &str, songs: &[crate::queue::SongRef], soon: bool) -> Result<Option<(u64, &'static str)>, String> {
    let mut country = "US";
    let mut among = None;
    for q in songs.iter().take(3).filter_map(|s| Question::about(&s.track, &s.title, &s.artist, "")) {
        for from in q.countries() {
            let found = search(&format!("{} {}", q.artist, q.title), "", from, soon).await?;
            if let Some(e) = q.pick(&found) {
                if fit(name, &e.artist_name) == 2 {
                    return Ok(Some((e.artist_id, *from)));
                }
                // "YOASOBI, Ayase" is YOASOBI there. (But others also have
                // songs together with HOYO-MiX.)
                among = among.or(Some((e.artist_id, *from)));
                break;
            }
        }
        country = q.countries()[0];
    }
    let found = search(name, "artistTerm", country, soon).await?;
    let mut count: HashMap<u64, usize> = HashMap::new();
    found.iter().filter(|e| fit(name, &e.artist_name) == 2).for_each(|e| *count.entry(e.artist_id).or_default() += 1);
    Ok(count.into_iter().max_by_key(|(id, n)| (*n, Reverse(*id))).map(|(id, _)| (id, country)).or(among))
}

/// Waits until another question may be asked: Apple allows some 20 a minute.
/// What the listener waits for (`soon`) goes before the rest.
async fn turn(soon: bool) {
    const MINUTE: Duration = Duration::from_secs(60);
    static ASKED: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
    let most = if soon { 19 } else { 14 };
    loop {
        let wait = {
            let mut asked = ASKED.lock().unwrap();
            asked.retain(|t| t.elapsed() < MINUTE);
            if asked.len() < most {
                asked.push_back(Instant::now());
                return;
            }
            MINUTE.saturating_sub(asked[asked.len() - most].elapsed())
        };
        tokio::time::sleep(wait + Duration::from_millis(50)).await;
    }
}

pub async fn get(what: &str, params: &[(&str, &str)], soon: bool) -> Result<Vec<Entry>, String> {
    turn(soon).await;
    let mut curl = crate::system::async_command("curl");
    curl.args(["--silent", "--show-error", "--fail", "--max-time", "20"]);
    let given: Vec<(&str, &str)> = params.iter().filter(|(_, v)| !v.is_empty()).copied().collect();
    let out = curl.arg(format!("https://itunes.apple.com/{what}?{}", crate::system::query(&given))).stdin(Stdio::null()).kill_on_drop(true).output().await.map_err(|e| format!("could not run curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().into());
    }
    entries(&out.stdout).ok_or_else(|| "the music catalogue sent something else".into())
}

fn entries(json: &[u8]) -> Option<Vec<Entry>> {
    let all: serde_json::Value = serde_json::from_slice(json).ok()?;
    Some(all["results"].as_array()?.iter().filter_map(|e| Entry::deserialize(e).ok()).collect())
}

// ── Finding the song among the answers ────────────────────────────────────────

/// A song on one album of the catalogue, or an album.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub track_id: u64,
    pub track_name: String,
    pub track_time_millis: f64,
    pub artist_id: u64,
    pub artist_name: String,
    /// These go up with time.
    pub collection_id: u64,
    pub collection_name: String,
    /// The album's artist, where that is another one.
    pub collection_artist_name: String,
    pub track_count: u32,
    pub primary_genre_name: String,
    pub artwork_url100: String,
    /// "2026-12-23T08:00:00Z"
    pub release_date: String,
}

/// What an album is to a song, from the best to show it with to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Home {
    Album,
    Ep,
    BestOf,
    /// Several artists' songs, or just this one.
    None,
}

impl Question {
    fn about(track: &Track, title: &str, artist: &str, album: &str) -> Option<Question> {
        if title.is_empty() || artist.is_empty() || artist == crate::locale::get().unknown {
            return None;
        }
        let also = search_candidates(&track.title, &track.artist).into_iter().map(|(_, title)| title).filter(|t| !is_version(t)).collect();
        Some(Question { artist: artist.into(), title: clean_song(title), also, version: versions(title), album: album.into(), secs: track.duration.as_secs_f64() })
    }

    fn key(&self) -> String {
        [&self.artist, &self.title, &self.version.join(" ")].map(String::as_str).join("\n")
    }

    /// Whose catalogues to look in: a song is listed there as it is written
    /// in its country, and elsewhere often in Latin letters only.
    fn countries(&self) -> &'static [&'static str] {
        let has = |script: fn(char) -> bool| self.title.chars().chain(self.artist.chars()).any(script);
        if has(lang::is_kana) {
            &["JP"]
        } else if has(lang::is_han) {
            &["JP", "TW"]
        } else {
            &["US", "JP"]
        }
    }

    fn is(&self, e: &Entry) -> bool {
        let name = normalize(&clean_song(&e.track_name));
        let named = !name.is_empty() && std::iter::once(&self.title).chain(&self.also).any(|t| normalize(t) == name);
        named && fit(&self.artist, &e.artist_name) > 0 && versions(&e.track_name) == self.version
    }

    /// This song, on the album to show it with.
    fn pick<'a>(&self, found: &'a [Entry]) -> Option<&'a Entry> {
        let same = || found.iter().filter(|e| self.is(e));
        // Another artist of that name may have a song of that name, too.
        let off = |e: &Entry| (e.track_time_millis / 1000.0 - self.secs).abs() as u64;
        let artist = same().min_by_key(|e| (Reverse(fit(&self.artist, &e.artist_name)), off(e)))?.artist_id;
        same().filter(|e| e.artist_id == artist).min_by_key(|e| (!self.album_is(e), e.home(&self.title), e.collection_id))
    }

    fn album_is(&self, e: &Entry) -> bool {
        let (said, found) = (normalize(&self.album), normalize(&e.album()));
        !said.is_empty() && e.home(&self.title) != Home::None && (said.contains(&found) || found.contains(&said))
    }

    fn answer(&self, e: &Entry) -> Answer {
        let answer = self.without_album(e.primary_genre_name.clone());
        // Another album than the one its file names is only a guess.
        if e.home(&self.title) == Home::None || !self.album.is_empty() && !self.album_is(e) {
            return answer;
        }
        Answer { album: e.album(), art: e.art(), ..answer }
    }

    /// No album but the one its file names, if any.
    fn without_album(&self, genre: String) -> Answer {
        Answer { album: self.album.clone(), genre, art: String::new(), said: self.album.clone(), day: today() }
    }
}

impl Entry {
    pub fn art(&self) -> String {
        self.artwork_url100.replace("100x100bb", "600x600bb")
    }

    /// The album's name, without "- EP" or that its sound was refreshed.
    pub fn album(&self) -> String {
        let name = self.collection_name.trim_end_matches(" - EP").trim_end_matches(" - Single");
        match name.rfind(['(', '[']) {
            Some(i) if name[i..].to_lowercase().contains("remaster") => name[..i].trim().into(),
            _ => name.trim().into(),
        }
    }

    fn home(&self, title: &str) -> Home {
        let words = self.collection_name.to_lowercase();
        // "Opening theme of the series X: Song" is a single, however long.
        let single = self.track_count < 2 || words.ends_with(" - single") || self.track_count < 7 && fit(&self.album(), title) == 1;
        if single || self.collection_artist_name.to_lowercase().contains("various") {
            Home::None
        } else if ["best", "greatest", "hits", "essential", "collection", "anthology", "ベスト", "精選"].iter().any(|w| words.contains(w)) {
            Home::BestOf
        } else if words.ends_with(" - ep") {
            Home::Ep
        } else {
            Home::Album
        }
    }
}

/// What a title says in brackets about which recording it is.
fn versions(title: &str) -> Vec<String> {
    let is_guest = |b: &str| ["feat", "ft.", "ft ", "with "].iter().any(|w| b.to_lowercase().starts_with(w));
    // The usual recording of an old song is a remastered one.
    let marks = bracket_contents(title).into_iter().filter(|b| is_version(b) && !is_guest(b) && !b.to_lowercase().contains("remaster"));
    marks.map(|b| normalize(&b)).collect()
}

/// How well two names fit: 2 if they are the same, 1 if one is among the
/// words of the other ("HOYO-MiX" and "Sān-Z & HOYO-MiX").
pub fn fit(a: &str, b: &str) -> u8 {
    if normalize(a) == normalize(b) {
        return 2;
    }
    let words = |s: &str| -> Vec<String> { s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect() };
    let (a, b) = (words(a), words(b));
    let among = |a: &[String], b: &[String]| !a.is_empty() && b.windows(a.len()).any(|w| w == a);
    u8::from(among(&a, &b) || among(&b, &a))
}

fn usual_genre(artist: &str, found: &[Entry]) -> Option<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for e in found.iter().filter(|e| fit(artist, &e.artist_name) == 2) {
        *count.entry(&e.primary_genre_name).or_default() += 1;
    }
    count.into_iter().max_by_key(|(genre, n)| (*n, Reverse(*genre))).map(|(genre, _)| genre.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, album: &str, genre: &str, secs: u64) -> Track {
        Track {
            id: 0,
            path: PathBuf::new(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            track_number: None,
            disc_number: None,
            duration: Duration::from_secs(secs),
            genre: genre.into(),
            year: None,
            play_count: 0,
            liked: false,
            date_played: None,
            yt_id: Some("abcdefghijk".into()),
        }
    }

    fn question(track: &Track) -> Question {
        let (title, artist) = crate::lyrics::display_names(&track.title, &track.artist);
        let album = said(track, &title, (false, false)).album;
        Question::about(track, &title, &artist, &album).unwrap()
    }

    /// (artist, title, seconds, album, songs on it), numbered in this order.
    fn catalogue(all: &[(&str, &str, u32, &str, u32)]) -> Vec<Entry> {
        let entry = |(i, &(artist, title, secs, album, songs)): (usize, &(&str, &str, u32, &str, u32))| Entry {
            artist_id: 1,
            artist_name: artist.into(),
            track_name: title.into(),
            track_time_millis: secs as f64 * 1000.0,
            collection_id: i as u64,
            collection_name: album.into(),
            track_count: songs,
            primary_genre_name: "J-Pop".into(),
            artwork_url100: "https://a/100x100bb.jpg".into(),
            ..Entry::default()
        };
        all.iter().enumerate().map(entry).collect()
    }

    fn album(q: &Question, found: &[Entry]) -> Option<String> {
        q.pick(found).map(|e| q.answer(e).album)
    }

    #[test]
    fn youtubes_own_words_for_a_song_dont_count() {
        let names = |album, genre, own| {
            let n = said(&song("【Ado】唱", "Ado", album, genre, 189), "唱", own);
            (n.album, n.genre)
        };
        assert_eq!(names("唱", "Music", (false, false)), ("".into(), "".into()));
        assert_eq!(names("残夢", "J-Pop", (false, false)), ("残夢".into(), "J-Pop".into()));
        // Unless the listener typed them.
        assert_eq!(names("唱", "Music", (true, true)), ("唱".into(), "Music".into()));
    }

    #[test]
    fn an_answer_counts_for_the_album_it_was_about() {
        let with = |album: &str, youtube: bool, own: bool| {
            let mut names = Names { album: album.into(), ..Names::default() };
            let found = Answer { album: "Night Songs".into(), genre: "J-Pop".into(), said: "夜の歌".into(), ..Answer::default() };
            names.take(found, youtube, (own, false));
            assert_eq!(names.genre, "J-Pop");
            names.album
        };
        assert_eq!(with("夜の歌", true, false), "Night Songs");
        assert_eq!(with("", true, false), "Night Songs");
        // The same song from another album, typed in, or emptied.
        assert_eq!(with("Best of", true, false), "Best of");
        assert_eq!(with("夜の歌", true, true), "夜の歌");
        assert_eq!(with("", true, true), "");
        // A file from elsewhere is only missing what it is missing.
        assert_eq!(with("夜の歌", false, false), "夜の歌");
        assert_eq!(with("", false, false), "Night Songs");
    }

    #[test]
    fn a_song_is_shown_with_the_album_it_came_out_on() {
        let found = catalogue(&[
            ("Ado", "ギラギラ", 276, "ギラギラ - Single", 1),
            ("Ado", "ギラギラ (Live At Zepp DiverCity, 2022)", 281, "Ado 1st Live『喜劇』", 16),
            ("Ado", "ギラギラ", 276, "Adoのベストアドバム", 20),
            ("Ado", "ギラギラ", 276, "狂言", 13),
            ("Somebody", "ギラギラ", 276, "Covers", 13),
        ]);
        assert_eq!(album(&question(&song("【Ado】ギラギラ", "Ado", "", "Music", 276)), &found).unwrap(), "狂言");
        // The file's own album, if the catalogue has it.
        assert_eq!(album(&question(&song("【Ado】ギラギラ", "Ado", "ベストアルバム「Adoのベストアドバム」", "Music", 276)), &found).unwrap(), "Adoのベストアドバム");
        assert_eq!(album(&question(&song("【Ado】ギラギラ", "Ado", "My mix", "Music", 276)), &found).unwrap(), "My mix");
        // A concert recording isn't the album's.
        let live = question(&song("【Ado】ギラギラ (Live)", "Ado", "", "Music", 276));
        assert_eq!(live.pick(&found).map(|e| e.collection_id), None);
        assert_eq!(usual_genre("Ado", &found).as_deref(), Some("J-Pop"));
        assert_eq!(usual_genre("YOASOBI", &found), None);
    }

    #[test]
    fn singles_are_no_albums_whatever_they_are_called() {
        let found = catalogue(&[
            ("MYTH & ROID", "VORACITY", 230, "TVアニメ「オーバーロードIII」オープニングテーマ「VORACITY」 - EP", 4),
            ("MYTH & ROID", "VORACITY", 231, "Lemon", 1),
            ("MYTH & ROID", "VORACITY", 232, "MUSEUM-THE BEST OF MYTH & ROID-", 16),
        ]);
        assert_eq!(album(&question(&song("VORACITY", "Myth & Roid", "", "", 231)), &found).unwrap(), "MUSEUM-THE BEST OF MYTH & ROID-");
        assert_eq!(album(&question(&song("VORACITY", "Myth & Roid", "", "", 231)), &found[..2]).unwrap(), "");
        let found = catalogue(&[("ILLIT", "It's Me", 138, "MAMIHLAPINATAPAI - EP", 5), ("YENA", "SMARTPHONE", 199, "SMARTPHONE - EP", 5)]);
        assert_eq!(album(&question(&song("ILLIT (아일릿) ‘It’s Me’ Official MV", "HYBE LABELS, ILLIT", "", "Music", 146)), &found).unwrap(), "MAMIHLAPINATAPAI");
        assert_eq!(album(&question(&song("SMARTPHONE", "YENA", "", "Music", 199)), &found).unwrap(), "SMARTPHONE");
    }

    #[test]
    fn artists_are_told_apart_and_found_in_company() {
        let mut found = catalogue(&[("Ado", "Magic", 144, "Another Ado's Songs", 9), ("ADO", "MAGIC", 172, "MAGIC - Single", 1)]);
        found[1].artist_id = 2;
        assert_eq!(album(&question(&song("【Ado】MAGIC", "Ado", "", "Music", 171)), &found).unwrap(), "");
        let found = catalogue(&[
            ("Sān-Z & HOYO-MiX", "Original Me (Instrumental)", 223, "Instrumentals", 9),
            ("Sān-Z & HOYO-MiX", "Original Me", 223, "Stars of Lyra+", 9),
        ]);
        let q = question(&song("Original Me (原色) - Astra Yao Ultimate Song | HOYO-MiX Official Lyrics", "Yxelixi", "", "Music", 223));
        let answer = q.answer(q.pick(&found).unwrap());
        assert_eq!((answer.album.as_str(), answer.art.as_str()), ("Stars of Lyra+", "https://a/600x600bb.jpg"));
        assert_eq!((fit("Ado", "Adolescence"), fit("米津玄師", "Kenshi Yonezu 米津玄師"), fit("Queen", "ABBA")), (0, 1, 0));
    }

    #[test]
    fn remastered_albums_go_by_their_name() {
        let found = catalogue(&[("The Beatles", "Come Together (Remastered 2009)", 259, "Abbey Road (Remastered)", 17)]);
        assert_eq!(album(&question(&song("Come Together", "The Beatles", "", "", 260)), &found).unwrap(), "Abbey Road");
    }

    #[test]
    fn songs_are_looked_for_where_they_are_from() {
        let countries = |title, artist| question(&song(title, artist, "", "", 1)).countries();
        assert_eq!(countries("うっせぇわ", "Ado"), ["JP"]);
        assert_eq!(countries("晴天", "周杰倫"), ["JP", "TW"]);
        assert_eq!(countries("Never Gonna Give You Up", "Rick Astley"), ["US", "JP"]);
    }

    #[test]
    fn answers_with_gaps_are_read() {
        let json = br#"{"resultCount":2,"results":[{"trackId":5,"trackName":"A","artworkUrl100":"https://a/100x100bb.jpg","trackTimeMillis":1500},{"trackId":"odd"}]}"#;
        let found = entries(json).unwrap();
        assert_eq!((found.len(), found[0].track_id, found[0].artwork_url100.as_str()), (1, 5, "https://a/100x100bb.jpg"));
        assert!(entries(b"<html>").is_none());
    }
}

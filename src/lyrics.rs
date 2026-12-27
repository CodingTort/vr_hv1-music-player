// ── Synced lyrics ─────────────────────────────────────────────────────────────
//
// Lookup order for a track:
//   1. `<song>.lrc` next to the audio file — drop one in to override anything
//   2. lyrics embedded in the file's tags (ID3 USLT, Vorbis LYRICS, MP4 ©lyr)
//   3. ~/.cache/lavanda/lyrics/ — results of earlier online lookups
//   4. LRCLIB (https://lrclib.net), a free community database of synced
//      lyrics. Like youtube.rs this shells out (to curl), so lavanda itself
//      still has no networking code. Turn it off with `lyrics_online = false`.
//   5. the subtitles people wrote for the song's YouTube video: as lyrics
//      when they are in the song's language, and otherwise for their timing.
//
// What the listener chose or pasted (`choose`) comes before all of these.
//
// Lyrics are always looked for in the language the song is sung in. How they
// are pronounced, and a translation, are worked out from them (`extras`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::lang::{self, is_kana, Reader};
use crate::library::models::Track;

const LRCLIB: &str = "https://lrclib.net/api";

/// LRCLIB asks clients to identify themselves with name, version and homepage.
const USER_AGENT: &str = concat!(
    "lavanda v",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/sheep-farm/lavanda)"
);

/// Synced lyrics are only trusted when their duration matches the file this
/// closely. Otherwise the timestamps belong to a different cut of the song
/// (a music video with an intro, a radio edit…) and lines would light up at
/// the wrong moments, so the words are shown unsynced instead.
const MAX_DURATION_DIFF: f64 = 3.0;

#[derive(Debug, Clone, PartialEq, Hash)]
pub struct LyricLine {
    /// When the line starts. Always zero for unsynced lyrics.
    pub time: Duration,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lyrics {
    /// Timestamped lines, sorted by time.
    Synced(Vec<LyricLine>),
    /// Words without timing.
    Plain(Vec<LyricLine>),
    Instrumental,
    NotFound,
    /// The online lookup failed (offline, curl missing…). Retried next time.
    Error(String),
}

/// What a lookup needs to know about a track.
#[derive(Debug, Clone)]
pub struct Query {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub duration: Duration,
    pub yt_id: Option<String>,
}

impl From<&Track> for Query {
    fn from(t: &Track) -> Self {
        Query {
            path: t.path.clone(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            duration: t.duration,
            yt_id: t.yt_id.clone(),
        }
    }
}

impl Query {
    /// The language the tags give away, if any.
    fn hinted(&self) -> Option<&'static str> {
        lang::from_title(&format!("{} {}", self.title, self.artist))
    }
}

/// A song's lyrics in the language it is sung in.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub lyrics: Lyrics,
    pub lang: Option<&'static str>,
    /// Romanised lines, when that is how the lyrics were uploaded.
    romanized: Option<Vec<String>>,
}

impl Sheet {
    fn new(lyrics: Lyrics, q: &Query) -> Sheet {
        let lang = lyrics.lines().and_then(language).or_else(|| q.hinted());
        Sheet { lyrics, lang, romanized: None }
    }

    pub fn failed(e: String) -> Sheet {
        Sheet { lyrics: Lyrics::Error(e), lang: None, romanized: None }
    }
}

/// The language of these lyrics. Romaji is Japanese, whatever its letters
/// look like (statistics take it for Shona).
fn language(lines: &[LyricLine]) -> Option<&'static str> {
    match lang::detect(&joined_text(lines)) {
        Some(cjk @ ("ja" | "ko" | "zh")) => Some(cjk),
        _ if lines_look_like_romaji(lines) => Some("ja"),
        other => other,
    }
}

impl Lyrics {
    pub fn lines(&self) -> Option<&[LyricLine]> {
        match self {
            Lyrics::Synced(l) | Lyrics::Plain(l) => Some(l),
            _ => None,
        }
    }

    pub fn is_synced(&self) -> bool {
        matches!(self, Lyrics::Synced(_))
    }
}

/// Finds lyrics for a track, trying local sources before going online.
pub async fn load(q: Query) -> Sheet {
    if let Some(own) = chosen(&q) {
        return own;
    }
    let found = find(q.clone()).await;
    // (Others may have been chosen while these were looked for.)
    chosen(&q).unwrap_or(found)
}

/// What the listener chose or pasted.
fn chosen(q: &Query) -> Option<Sheet> {
    Some(Sheet::new(chosen_record(&q.path)?.into_lyrics(), q))
}

async fn find(q: Query) -> Sheet {
    let local = q.clone();
    // File reads and tag parsing block, so keep them off the async executor.
    let online = crate::config::get().lyrics_online;
    let local = tokio::task::spawn_blocking(move || load_local(&local)).await.ok().flatten();
    let cached = match local {
        Some(Local::File(found)) => return Sheet::new(found, &q),
        Some(Local::Cached(r)) => Some(r),
        None => None,
    };
    // Looked up by an older version, which didn't look everywhere: once more.
    let settled = |r: &Record| r.checked >= LOOKUP_VERSION || (r.is_synced() && !r.interleaved() && !r.foreign_to(&q));
    let record = match cached {
        Some(r) if !online || settled(&r) => Some(r),
        old if online => match look_up(&q).await {
            Ok(Some(new)) => {
                store_cache(&q.path, &new);
                Some(new)
            }
            Ok(None) => old,
            Err(e) if old.is_none() => return Sheet::failed(e),
            Err(_) => old,
        },
        other => other,
    };
    let Some(record) = record else { return Sheet::new(Lyrics::NotFound, &q) };
    let sheet = Sheet::new(record.into_lyrics(), &q);
    if online { in_own_script(sheet, &q).await } else { sheet }
}

/// Raised when lookups learn to find more, so earlier poor results are
/// looked up again, once.
const LOOKUP_VERSION: u32 = 2;

async fn look_up(q: &Query) -> Result<Option<Record>, String> {
    let mut found = fetch_lrclib(q).await?;
    if !found.as_ref().is_some_and(Record::is_synced) {
        if let Some(better) = with_captions(q, found.as_ref()).await {
            found = Some(better);
        }
    }
    if let Some(r) = &mut found {
        r.checked = LOOKUP_VERSION;
    }
    Ok(found)
}

/// Lyrics somebody uploaded in Latin letters, for a Japanese or Korean song:
/// the same lines in the song's own script, on the same timing. Lines
/// without a counterpart stay as they are.
async fn in_own_script(sheet: Sheet, q: &Query) -> Sheet {
    let Some(lines) = sheet.lyrics.lines() else { return sheet };
    let own = match (lang::detect(&joined_text(lines)), q.hinted()) {
        (Some("ja" | "ko" | "zh"), _) => return sheet,
        (_, Some(l)) => l,
        _ if sheet.lang == Some("ja") => "ja",
        _ => return sheet,
    };
    let synced = sheet.lyrics.is_synced();
    let found = if own == "ko" { find_korean(q.clone()).await } else { find_japanese(q.clone()).await };
    let Some(theirs) = found.lines().map(<[LyricLine]>::to_vec) else { return sheet };
    if !synced {
        return Sheet { lang: Some(own), lyrics: found, romanized: None };
    }
    let spelled = if own == "ko" { Ok(romanize_korean(theirs.clone())) } else { romanize(theirs.clone(), true).await };
    let Ok(spelled) = spelled else { return Sheet { lang: Some(own), lyrics: found, romanized: None } };
    let spelled: Vec<String> = spelled.into_iter().map(|l| l.text).collect();
    let native = retime(lines, lines, &theirs, &spelled);
    let matched = native.iter().zip(lines).filter(|(a, b)| a.text != b.text).count();
    // Too few in common: the upload was a translation, not a romanisation,
    // so the song's own lyrics are shown with their own timing.
    if matched * 3 < lines.len() {
        return Sheet { lang: Some(own), lyrics: found, romanized: None };
    }
    let romanized = (!machine_made(&joined_text(lines))).then(|| lines.iter().map(|l| tidy_spacing(&l.text)).collect());
    Sheet { lang: Some(own), romanized, lyrics: Lyrics::Synced(native) }
}

// ── Captions ──────────────────────────────────────────────────────────────────

/// Synced lyrics from the video's subtitles: their words if they are in the
/// song's language, else their timing for words found elsewhere.
async fn with_captions(q: &Query, found: Option<&Record>) -> Option<Record> {
    let info = crate::video::info(q.yt_id.as_deref()?).await.ok()?;
    let plain = found.and_then(|r| r.plain_lyrics.clone()).unwrap_or_default();
    let own = lang::detect(&plain).or_else(|| q.hinted()).or(info.language.as_deref().and_then(|l| lang::LANGUAGES.iter().map(|(c, _)| *c).chain(["zh", "he"]).find(|c| *c == l)))?;
    let secs = q.duration.as_secs_f64();
    let record = |lines: &[LyricLine]| Record {
        track_name: Some(q.title.clone()),
        artist_name: Some(q.artist.clone()),
        duration: Some(secs),
        plain_lyrics: Some(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")),
        synced_lyrics: Some(to_lrc(lines)),
        ..Record::default()
    };

    // Subtitles in the song's own language are the lyrics.
    let mut tracks: Vec<Vec<LyricLine>> = Vec::new();
    for (_, url) in info.captions.iter().filter(|(l, _)| l.split('-').next() == Some(own)) {
        if let Some(lines) = caption_lines(url).await.filter(|l| l.len() >= 8 && lang::detect(&joined_text(l)) == Some(own)) {
            tracks.push(lines);
        }
    }
    // Simplified and traditional Chinese, say: the one written like the
    // lyrics already found.
    let have = char_pairs(&plain);
    if let Some(best) = tracks.iter().max_by_key(|l| char_pairs(&joined_text(l)).intersection(&have).count()) {
        return Some(record(best));
    }

    // Otherwise, lyrics timed for another cut of the song (without the
    // video's intro) may fit once shifted. Subtitles in any language say
    // when lines are sung, so the shift is measured, not guessed.
    let other_cut = other_cuts(q, own).await?;
    let (_, url) = info.captions.first()?;
    let sung: Vec<f64> = caption_lines(url).await?.iter().filter(|l| !l.text.is_empty()).map(|l| l.time.as_secs_f64()).collect();
    other_cut.into_iter().find_map(|lines| {
        let shift = common_shift(&lines, &sung)?;
        let moved: Vec<LyricLine> =
            lines.into_iter().map(|l| LyricLine { time: Duration::from_secs_f64((l.time.as_secs_f64() + shift).max(0.0)), text: l.text }).collect();
        (moved.last()?.time.as_secs_f64() < secs + MAX_DURATION_DIFF).then(|| record(&moved))
    })
}

/// Synced lyrics for recordings of the song that are longer or shorter.
async fn other_cuts(q: &Query, own: &str) -> Option<Vec<Vec<LyricLine>>> {
    let (artist, title) = search_candidates(&q.title, &q.artist).into_iter().next()?;
    let body = lrclib_get("search", &[("q", format!("{artist} {title}").trim())]).await.ok()??;
    let list: Vec<Record> = serde_json::from_str(&body).ok()?;
    let want = normalize(&title);
    Some(
        list.into_iter()
            .filter(|r| normalize(r.track_name.as_deref().unwrap_or("")).contains(&want) && !r.interleaved())
            .filter_map(|r| parse_lrc(r.synced_lyrics.as_deref()?))
            .filter(|l| lang::detect(&joined_text(l)) == Some(own))
            .take(4)
            .collect(),
    )
}

/// The one shift that puts nearly all lines at a moment something is sung.
/// `None` unless it is clear: most lines agree, and no other shift comes near.
fn common_shift(lines: &[LyricLine], sung: &[f64]) -> Option<f64> {
    let times: Vec<f64> = lines.iter().filter(|l| !l.text.trim().is_empty()).map(|l| l.time.as_secs_f64()).collect();
    if times.len() < 12 || sung.len() < 12 {
        return None;
    }
    let mut sorted = sung.to_vec();
    sorted.sort_by(f64::total_cmp);
    // Lines within 0.4 s of something sung, and how far off they are.
    let agree = |shift: f64| {
        let (mut n, mut off) = (0usize, 0.0f64);
        for t in &times {
            let t = t + shift;
            let i = sorted.partition_point(|s| *s < t);
            let near = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|j| sorted.get(j)).map(|s| s - t).min_by(|a, b| a.abs().total_cmp(&b.abs()));
            if let Some(d) = near.filter(|d| d.abs() < 0.4) {
                n += 1;
                off += d;
            }
        }
        (n, off / n.max(1) as f64)
    };
    let mut shifts: Vec<i64> = sorted.iter().flat_map(|s| times.iter().map(move |t| ((s - t) * 10.0).round() as i64)).collect();
    shifts.sort_unstable();
    shifts.dedup();
    let scored: Vec<(usize, f64)> = shifts.iter().map(|&s| (agree(s as f64 / 10.0).0, s as f64 / 10.0)).collect();
    let &(best, shift) = scored.iter().max_by_key(|(n, _)| *n)?;
    let rival = scored.iter().filter(|(_, s)| (s - shift).abs() > 2.0).map(|(n, _)| *n).max().unwrap_or(0);
    (best * 100 >= times.len() * 80 && best * 100 >= rival * 130).then(|| shift + agree(shift).1)
}

async fn caption_lines(url: &str) -> Option<Vec<LyricLine>> {
    parse_captions(&String::from_utf8(lang::fetch(url).await.ok()?).ok()?)
}

/// YouTube's subtitle format: events with a start, a length and text.
fn parse_captions(json: &str) -> Option<Vec<LyricLine>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut end = 0u64;
    for e in v["events"].as_array()? {
        let text: String = e["segs"].as_array().into_iter().flatten().filter_map(|s| s["utf8"].as_str()).collect();
        let text = text.replace(['\n', '\u{200b}'], " ").replace(['♪', '♫'], "");
        let text = text.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        let Some(start) = e["tStartMs"].as_u64().filter(|_| !text.is_empty() && !is_marker(&text)) else { continue };
        // A long silence is an instrumental part.
        if !lines.is_empty() && start > end + 6000 {
            lines.push(LyricLine { time: Duration::from_millis(end), text: String::new() });
        }
        end = start + e["dDurationMs"].as_u64().unwrap_or(0);
        lines.push(LyricLine { time: Duration::from_millis(start), text });
    }
    (!lines.is_empty()).then_some(lines)
}

fn to_lrc(lines: &[LyricLine]) -> String {
    lines
        .iter()
        .map(|l| {
            let ms = l.time.as_millis();
            format!("[{:02}:{:02}.{:02}]{}\n", ms / 60_000, ms / 1000 % 60, ms / 10 % 100, l.text)
        })
        .collect()
}

/// Every two neighbouring letters, to see how alike two texts are.
fn char_pairs(text: &str) -> HashSet<(char, char)> {
    let c: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    c.windows(2).map(|w| (w[0], w[1])).collect()
}

// ── Pronunciation and translation ─────────────────────────────────────────────

/// One of the things shown along with the lyrics, a value per line.
#[derive(Debug, Clone, PartialEq)]
pub enum Extra {
    /// Readings over the characters: furigana, pinyin.
    Readings(Vec<Vec<Ruby>>),
    Pronunciation(Vec<String>),
    /// In this language.
    Translation(String, Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Want {
    Furigana,
    PinyinAbove,
    Pronunciation,
    Translation,
}

impl Want {
    const ALL: [Want; 4] = [Want::Furigana, Want::PinyinAbove, Want::Pronunciation, Want::Translation];

    /// Whether it is switched on in the settings.
    pub fn is_on(self, cfg: &Config) -> bool {
        match self {
            Want::Furigana => cfg.lyrics_furigana,
            Want::PinyinAbove => cfg.lyrics_pinyin_above,
            Want::Pronunciation => cfg.lyrics_pronunciation,
            Want::Translation => cfg.lyrics_translation,
        }
    }

    pub fn set(self, cfg: &mut Config, on: bool) {
        *match self {
            Want::Furigana => &mut cfg.lyrics_furigana,
            Want::PinyinAbove => &mut cfg.lyrics_pinyin_above,
            Want::Pronunciation => &mut cfg.lyrics_pronunciation,
            Want::Translation => &mut cfg.lyrics_translation,
        } = on;
    }
}

/// What can be shown for a language at all.
pub fn offers(lang: Option<&str>, want: Want) -> bool {
    match want {
        Want::Furigana => lang == Some("ja"),
        Want::PinyinAbove => lang == Some("zh"),
        Want::Pronunciation => lang.is_some_and(|l| !matches!(lang::reader(l), Reader::NotNeeded | Reader::None)),
        Want::Translation => !lang.is_some_and(|l| lang::same(l, &lang::target())),
    }
}

/// Works out one extra for a song. What needed the network is kept on disk.
pub async fn extra(sheet: &Sheet, q: Query, want: Want) -> Result<Extra, String> {
    let lines = sheet.lyrics.lines().unwrap_or_default().to_vec();
    let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    let lang = sheet.lang.unwrap_or("");
    match want {
        Want::Furigana => furigana(texts).await.map(Extra::Readings),
        Want::PinyinAbove => lang::pinyin(&texts).await.map(Extra::Readings),
        Want::Pronunciation => {
            if let Some(r) = &sheet.romanized {
                return Ok(Extra::Pronunciation(blank_repeats(r.clone(), &texts)));
            }
            let read = match lang::reader(lang) {
                Reader::Japanese => romaji(q, lines).await?,
                Reader::Korean => romanize_korean(lines).into_iter().map(|l| l.text).collect(),
                Reader::Chinese => lang::pinyin(&texts).await?.iter().map(|p| lang::spell_out(p)).collect(),
                Reader::Letters => lang::transliterate(lang, &texts),
                Reader::Online => kept(&texts, "read", lang::read_online(&texts, lang)).await?,
                Reader::NotNeeded | Reader::None => Vec::new(),
            };
            Ok(Extra::Pronunciation(blank_repeats(read, &texts)))
        }
        Want::Translation => {
            let to = lang::target();
            let kind = format!("to-{to}");
            let lines = kept(&texts, &kind, lang::translate(&texts, sheet.lang, &to)).await?;
            Ok(Extra::Translation(to, lines))
        }
    }
}

/// This session's lyrics and what was worked out from them, for both the
/// desktop app and the terminal client.
#[derive(Default)]
pub struct Book {
    sheets: HashMap<PathBuf, Arc<Sheet>>,
    extras: HashMap<(PathBuf, Want), Result<Extra, String>>,
    loading: HashSet<(PathBuf, Option<Want>)>,
    /// Goes up when something is forgotten: what was asked for before that
    /// doesn't count any more.
    turn: u32,
}

/// Work for a background task; its result goes back with `Book::finish`.
pub enum Job {
    Sheet(u32, Query),
    Extra(u32, Arc<Sheet>, Query, Want),
}

#[derive(Debug, Clone)]
pub enum Done {
    Sheet(u32, PathBuf, Arc<Sheet>),
    Extra(u32, PathBuf, Want, Result<Extra, String>),
}

impl Job {
    pub async fn run(self) -> Done {
        match self {
            Job::Sheet(turn, q) => Done::Sheet(turn, q.path.clone(), Arc::new(load(q).await)),
            Job::Extra(turn, sheet, q, want) => Done::Extra(turn, q.path.clone(), want, extra(&sheet, q, want).await),
        }
    }
}

/// The extras switched on in the settings.
pub fn wanted() -> Vec<Want> {
    let cfg = crate::config::get();
    Want::ALL.into_iter().filter(|w| w.is_on(&cfg)).collect()
}

impl Book {
    /// What still has to be found for this song. Failures are tried again.
    pub fn needed(&mut self, q: &Query) -> Vec<Job> {
        let sheet = match self.sheets.get(&q.path) {
            Some(s) if !matches!(s.lyrics, Lyrics::Error(_)) => s.clone(),
            _ => {
                let new = self.loading.insert((q.path.clone(), None));
                return if new { vec![Job::Sheet(self.turn, q.clone())] } else { Vec::new() };
            }
        };
        if sheet.lyrics.lines().is_none() {
            return Vec::new();
        }
        wanted()
            .into_iter()
            .filter(|w| offers(sheet.lang, *w))
            .filter(|w| !matches!(self.extras.get(&(q.path.clone(), *w)), Some(Ok(_))))
            .filter(|w| self.loading.insert((q.path.clone(), Some(*w))))
            .map(|w| Job::Extra(self.turn, sheet.clone(), q.clone(), w))
            .collect()
    }

    pub fn finish(&mut self, done: Done) {
        match done {
            Done::Sheet(turn, ..) | Done::Extra(turn, ..) if turn != self.turn => {}
            Done::Sheet(_, path, sheet) => {
                self.loading.remove(&(path.clone(), None));
                self.sheets.insert(path, sheet);
            }
            Done::Extra(_, path, want, result) => {
                self.loading.remove(&(path.clone(), Some(want)));
                self.extras.insert((path, want), result);
            }
        }
    }

    pub fn sheet(&self, path: &Path) -> Option<&Sheet> {
        self.sheets.get(path).map(Arc::as_ref)
    }

    fn extra(&self, path: &Path, want: Want) -> Option<&Extra> {
        if !wanted().contains(&want) {
            return None;
        }
        self.extras.get(&(path.to_path_buf(), want))?.as_ref().ok()
    }

    pub fn readings(&self, path: &Path) -> Option<&[Vec<Ruby>]> {
        match self.extra(path, Want::Furigana).or_else(|| self.extra(path, Want::PinyinAbove))? {
            Extra::Readings(r) => Some(r),
            _ => None,
        }
    }

    pub fn pronunciation(&self, path: &Path) -> Option<&[String]> {
        match self.extra(path, Want::Pronunciation)? {
            Extra::Pronunciation(p) => Some(p),
            _ => None,
        }
    }

    pub fn translation(&self, path: &Path) -> Option<&[String]> {
        match self.extra(path, Want::Translation)? {
            Extra::Translation(_, t) => Some(t),
            _ => None,
        }
    }

    /// What to say about extras that are on but not there.
    pub fn note(&self, path: &Path) -> Option<String> {
        let sheet = self.sheet(path)?;
        sheet.lyrics.lines()?;
        for w in wanted() {
            let key = (path.to_path_buf(), w);
            if let Some(Err(e)) = self.extras.get(&key) {
                return Some(e.clone());
            }
            if self.loading.contains(&(path.to_path_buf(), Some(w))) && w == Want::Translation {
                return Some("Translating…".into());
            }
        }
        if wanted().contains(&Want::Pronunciation) && sheet.lang.is_some_and(|l| lang::reader(l) == Reader::None) {
            return Some(format!("There is no reliable way yet to show how {} is pronounced", lang::name(sheet.lang?)));
        }
        None
    }

    /// After the language to translate to changed.
    pub fn forget_translations(&mut self) {
        self.extras.retain(|(_, w), _| *w != Want::Translation);
        self.start_over();
    }

    /// The song's lyrics are to be read again.
    pub fn forget(&mut self, path: &Path) {
        self.sheets.remove(path);
        self.extras.retain(|(p, _), _| p != path);
        self.start_over();
    }

    fn start_over(&mut self) {
        self.turn += 1;
        self.loading.clear();
    }
}

/// A line that is the same pronounced as written (English in a Korean song)
/// isn't shown twice.
fn blank_repeats(read: Vec<String>, texts: &[String]) -> Vec<String> {
    read.into_iter().zip(texts).map(|(r, t)| if normalize(&r) == normalize(t) { String::new() } else { r }).collect()
}

/// The saved answer for exactly these lines, or `work`'s, saved.
async fn kept(texts: &[String], kind: &str, work: impl std::future::Future<Output = Result<Vec<String>, String>>) -> Result<Vec<String>, String> {
    let key = fnv1a(texts.join("\n").as_bytes());
    let path = crate::system::cache_dir().join(format!("lyrics/text-{key:016x}.{kind}.json"));
    if let Some(saved) = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok()) {
        if saved.len() == texts.len() {
            return Ok(saved);
        }
    }
    let lines = work.await?;
    if let Ok(json) = serde_json::to_string(&lines) {
        let _ = crate::persist::write_atomic(&path, &json);
    }
    Ok(lines)
}

/// The languages of songs whose lyrics are already on disk, or whose tags
/// tell: (code, number of songs), most first.
pub fn languages_of(tracks: &[Query]) -> Vec<(&'static str, usize)> {
    let mut count: HashMap<&'static str, usize> = Default::default();
    for q in tracks {
        let lyrics = chosen_record(&q.path).or_else(|| cached_record(&q.path)).map(Record::into_lyrics);
        // Tags in kana or hangul beat an upload in Latin letters.
        if let Some(l) = q.hinted().or_else(|| language(lyrics.as_ref()?.lines()?)) {
            *count.entry(l).or_default() += 1;
        }
    }
    let mut list: Vec<_> = count.into_iter().collect();
    list.sort_by_key(|(l, n)| (std::cmp::Reverse(*n), *l));
    list
}

enum Local {
    /// A sidecar .lrc or embedded lyrics.
    File(Lyrics),
    /// A previous LRCLIB result.
    Cached(Record),
}

fn cached_record(audio: &Path) -> Option<Record> {
    serde_json::from_str(&std::fs::read_to_string(cache_path(audio)).ok()?).ok()
}

fn chosen_record(audio: &Path) -> Option<Record> {
    crate::persist::get(|db| db.chosen_lyrics.get(audio).cloned())
}

fn load_local(q: &Query) -> Option<Local> {
    if let Some(found) = std::fs::read_to_string(q.path.with_extension("lrc"))
        .ok()
        .and_then(|text| from_text(&text))
    {
        return Some(Local::File(found));
    }
    if let Some(found) = embedded_lyrics(&q.path).and_then(|text| from_text(&text)) {
        return Some(Local::File(found));
    }
    cached_record(&q.path).map(Local::Cached)
}

fn embedded_lyrics(path: &Path) -> Option<String> {
    use lofty::prelude::*;
    let tagged = lofty::probe::Probe::open(path).ok()?.read().ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    tag.get_string(&ItemKey::Lyrics).map(str::to_owned)
}

/// Reads lyrics that may or may not be in LRC format.
fn from_text(text: &str) -> Option<Lyrics> {
    if let Some(lines) = parse_lrc(text) {
        return Some(Lyrics::Synced(lines));
    }
    plain_lines(text).map(Lyrics::Plain)
}

fn plain_lines(text: &str) -> Option<Vec<LyricLine>> {
    let mut lines: Vec<LyricLine> = Vec::new();
    for raw in text.lines() {
        let text = raw.trim().to_string();
        if is_marker(&text) {
            continue;
        }
        // Keep single blank lines between stanzas, drop runs of them.
        if text.is_empty() && lines.last().is_none_or(|l| l.text.is_empty()) {
            continue;
        }
        lines.push(LyricLine { time: Duration::ZERO, text });
    }
    while lines.last().is_some_and(|l| l.text.is_empty()) {
        lines.pop();
    }
    (!lines.is_empty()).then_some(lines)
}

/// A line that isn't sung, such as "[Music]" or "[Chorus]".
fn is_marker(line: &str) -> bool {
    line.trim().strip_prefix('[').and_then(|l| l.strip_suffix(']')).is_some_and(|l| !l.contains(['[', ']']))
}

// ── LRC ───────────────────────────────────────────────────────────────────────

/// Parses LRC text into lines sorted by time. `None` if nothing is timestamped.
///
/// Handles several timestamps on one line (`[00:12.00][01:30.00]chorus`), the
/// `[offset:±ms]` tag, and enhanced-LRC word timings (`<00:18.89>word`), which
/// LRCLIB now includes and which are stripped for line-by-line display.
fn parse_lrc(text: &str) -> Option<Vec<LyricLine>> {
    let mut offset_ms: i64 = 0;
    let mut lines = Vec::new();

    for raw in text.lines() {
        let mut rest = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps = Vec::new();
        while let Some(inner) = rest.strip_prefix('[') {
            let Some(end) = inner.find(']') else { break };
            let Some(time) = parse_timestamp(&inner[..end]) else {
                // A metadata line ([ar:…], [offset:…]) or bracketed lyric text.
                if stamps.is_empty() {
                    if let Some(v) = inner[..end].strip_prefix("offset:") {
                        offset_ms = v.trim().parse().unwrap_or(0);
                    }
                }
                break;
            };
            stamps.push(time);
            rest = inner[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            continue;
        }
        let text = if is_marker(rest) { String::new() } else { strip_word_stamps(rest) };
        lines.extend(stamps.into_iter().map(|time| LyricLine { time, text: text.clone() }));
    }

    if lines.is_empty() {
        return None;
    }
    if offset_ms != 0 {
        // A positive offset makes lyrics appear sooner.
        for l in &mut lines {
            let ms = l.time.as_millis() as i64 - offset_ms;
            l.time = Duration::from_millis(ms.max(0) as u64);
        }
    }
    // Stable, so lines sharing a timestamp keep their order in the file.
    lines.sort_by_key(|l| l.time);
    Some(lines)
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx`.
fn parse_timestamp(tag: &str) -> Option<Duration> {
    let (min, sec) = tag.split_once(':')?;
    let min: u64 = min.trim().parse().ok()?;
    let sec: f64 = sec.trim().replacen(':', ".", 1).parse().ok()?;
    (sec.is_finite() && sec >= 0.0).then(|| Duration::from_secs_f64(min as f64 * 60.0 + sec))
}

/// `<00:18.89>Paper <00:19.25>boats` → `Paper boats`.
fn strip_word_stamps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('>') {
            Some(end) if parse_timestamp(&after[..end]).is_some() => rest = &after[end + 1..],
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

// ── LRCLIB ────────────────────────────────────────────────────────────────────

/// An LRCLIB record. Also the on-disk cache format, so cached lookups go
/// through exactly the same conversion as fresh ones.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
    /// Ours, not LRCLIB's: an interleaved upload kept because a fresh
    /// lookup found nothing cleaner, so it isn't looked up on every play.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rechecked: bool,
    /// Ours too: which version of the lookup found this.
    #[serde(skip_serializing_if = "is_zero")]
    checked: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Record {
    fn is_synced(&self) -> bool {
        self.synced_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    fn lang(&self) -> Option<&'static str> {
        let text = self.synced_lyrics.as_deref().or(self.plain_lyrics.as_deref())?;
        lang::detect(&parse_lrc(text).map_or_else(|| text.to_string(), |l| joined_text(&l)))
    }

    /// In another language than the song's tags say: a translation somebody
    /// uploaded as the lyrics.
    fn foreign_to(&self, q: &Query) -> bool {
        q.hinted().is_some_and(|own| self.lang() != Some(own))
    }

    /// Whether the synced lyrics weave a second line (usually a translation)
    /// in at the same timestamps as the sung ones, for a fifth or more of
    /// their timestamps.
    fn interleaved(&self) -> bool {
        let Some(lines) = self.synced_lyrics.as_deref().and_then(parse_lrc) else { return false };
        let mut times: Vec<Duration> = lines.iter().filter(|l| !l.text.trim().is_empty()).map(|l| l.time).collect();
        let total = times.len();
        times.dedup();
        total > 0 && (total - times.len()) * 5 >= times.len()
    }

    fn into_lyrics(self) -> Lyrics {
        if let Some(lines) = self.synced_lyrics.as_deref().and_then(parse_lrc) {
            return Lyrics::Synced(lines);
        }
        if let Some(lines) = self.plain_lyrics.as_deref().and_then(plain_lines) {
            return Lyrics::Plain(lines);
        }
        if self.instrumental == Some(true) {
            Lyrics::Instrumental
        } else {
            Lyrics::NotFound
        }
    }
}

async fn fetch_lrclib(q: &Query) -> Result<Option<Record>, String> {
    let secs = q.duration.as_secs_f64();
    let candidates = search_candidates(&q.title, &q.artist);

    // 1. The exact signature — what properly tagged files hit. Also tried with
    //    the cleaned-up artist and title, when those differ.
    let duration = format!("{}", secs.round() as u64);
    let mut attempts: Vec<(&str, &str)> = vec![(q.title.as_str(), q.artist.as_str())];
    if let Some((artist, title)) = candidates.first() {
        if title != q.title.trim() || artist != q.artist.trim() {
            attempts.push((title.as_str(), artist.as_str()));
        }
    }
    let mut interleaved_match = None;
    for (title, artist) in attempts {
        let mut params = vec![("track_name", title), ("artist_name", artist)];
        if secs > 0.0 {
            params.push(("duration", duration.as_str()));
        }
        let Some(body) = lrclib_get("get", &params).await? else { continue };
        let record: Record =
            serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
        let record = check_timing(record, secs);
        if !record.interleaved() && !record.foreign_to(q) && record.is_synced() {
            return Ok(Some(record));
        }
        // A translation woven in on the same timestamps: look for a clean
        // upload first, and use this one only if there is none.
        if interleaved_match.is_none() {
            interleaved_match = Some(record);
        }
    }

    // 2. Searches with the artist and title cleaned up, for tags copied from
    //    YouTube such as "【Ado】患者A (Patient A)" or
    //    "YENA (최예나) - 캐치 캐치 (Catch Catch) MV". Cleanups can be
    //    ambiguous, so several readings are tried in turn.
    let mut found: Option<Record> = None;
    for (artist, title) in &candidates {
        let query = format!("{artist} {title}");
        let Some(body) = lrclib_get("search", &[("q", query.trim())]).await? else { continue };
        let list: Vec<Record> =
            serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
        let Some(record) = pick(list, secs, title, q.hinted()).map(|r| check_timing(r, secs)) else { continue };
        if record.is_synced() && !record.interleaved() && !record.foreign_to(q) {
            return Ok(Some(record));
        }
        // Keep the best of the rest: in the song's language, then synced.
        let worth = |r: &Record| (!r.foreign_to(q), r.is_synced());
        let better = found.as_ref().is_none_or(|old| worth(&record) > worth(old));
        if better {
            found = Some(record);
        }
    }
    let usable = |r: &Record| r.is_synced() && !r.foreign_to(q);
    if interleaved_match.as_ref().is_some_and(usable) {
        return Ok(interleaved_match);
    }
    if found.as_ref().is_some_and(usable) {
        return Ok(found);
    }

    // 3. The song's name alone. Covers are often filed only under the
    //    original artist (Ado's "Overdose" is natori's song). This search
    //    returns other songs sharing the name, so `pick_by_name` is strict.
    let japanese = q.hinted() == Some("ja") || has_japanese(&format!("{} {}", q.title, q.artist));
    let mut tried: Vec<String> = Vec::new();
    for (_, title) in &candidates {
        let norm = normalize(title);
        if norm.is_empty() || tried.contains(&norm) {
            continue;
        }
        if tried.len() >= 3 {
            break;
        }
        tried.push(norm);
        let Some(body) = lrclib_get("search", &[("track_name", title.as_str())]).await? else { continue };
        let list: Vec<Record> =
            serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
        // One in the song's language first; else one in romaji, which leads to
        // it (`in_own_script`).
        let own = list.iter().filter(|r| !r.foreign_to(q)).cloned().collect();
        if let Some(r) = pick_by_name(own, secs, title, japanese).or_else(|| pick_by_name(list, secs, title, japanese)) {
            return Ok(Some(check_timing(r, secs)));
        }
    }
    Ok(found.or(interleaved_match))
}

/// For a search by song name alone, which also finds unrelated songs with
/// the same name: only the exact name, with synced lyrics timed within a few
/// seconds of the file, and for a Japanese track lyrics in Japanese or in
/// romaji (an English "Overdose" of the same length is not Ado's).
fn pick_by_name(candidates: Vec<Record>, secs: f64, title: &str, japanese: bool) -> Option<Record> {
    let want = normalize(title);
    let diff = |r: &Record| (r.duration.unwrap_or(f64::MAX) - secs).abs();
    candidates
        .into_iter()
        .filter(|r| {
            let synced = r.synced_lyrics.as_deref().filter(|s| !s.trim().is_empty());
            !want.is_empty()
                && normalize(r.track_name.as_deref().unwrap_or("")) == want
                && diff(r) <= MAX_DURATION_DIFF
                && synced.is_some_and(|s| !japanese || has_japanese(s) || parse_lrc(s).is_some_and(|l| lines_look_like_romaji(&l)))
        })
        .min_by(|a, b| diff(a).total_cmp(&diff(b)))
}

/// Drops synced lyrics that run past the end of the track. LRCLIB's stated
/// durations are not always right, but lines timed beyond the end of the file
/// were certainly timed for a longer cut and would light up at the wrong
/// moments, so only the words are kept.
fn check_timing(mut record: Record, secs: f64) -> Record {
    let last = record.synced_lyrics.as_deref().and_then(parse_lrc).and_then(|l| l.last().map(|l| l.time));
    if secs > 0.0 && last.is_some_and(|t| t.as_secs_f64() > secs + MAX_DURATION_DIFF) {
        record.synced_lyrics = None;
    }
    record
}

/// Chooses among search results: synced lyrics whose duration fits the file,
/// else the words alone from a result that is plausibly the same song.
fn pick(candidates: Vec<Record>, secs: f64, title: &str, own: Option<&str>) -> Option<Record> {
    let diff = |r: &Record| (r.duration.unwrap_or(f64::MAX) - secs).abs();
    let has = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
    let want = normalize(title);
    let same_song = |r: &Record| {
        let name = normalize(r.track_name.as_deref().unwrap_or(""));
        !want.is_empty() && !name.is_empty() && (name.contains(&want) || want.contains(&name))
    };

    // The language it is sung in: from the tags, or, when uploads disagree,
    // Japanese, Korean or Chinese (the others are translations or spelled
    // out in Latin letters), as long as it isn't a lone odd one out.
    let fits = |r: &&Record| has(&r.synced_lyrics) && diff(r) <= MAX_DURATION_DIFF && same_song(r);
    let langs: Vec<&str> = candidates.iter().filter(fits).filter_map(Record::lang).collect();
    let own = own.or_else(|| ["ja", "ko", "zh"].into_iter().find(|l| langs.iter().filter(|x| x == &l).count() * 3 >= langs.len().max(1)));
    let foreign = |r: &Record| own.is_some_and(|o| r.lang() != Some(o));

    // Closest length among uploads of the right song, preferring clean over
    // an upload with a translation woven in. A result whose name doesn't
    // match is still accepted (search queries already carry the title), just
    // ranked below ones that do.
    let synced = candidates
        .iter()
        .filter(|r| has(&r.synced_lyrics) && diff(r) <= MAX_DURATION_DIFF)
        .min_by(|a, b| {
            (!same_song(a))
                .cmp(&(!same_song(b)))
                .then(foreign(a).cmp(&foreign(b)))
                .then(a.interleaved().cmp(&b.interleaved()))
                .then(diff(a).total_cmp(&diff(b)))
        });
    if let Some(r) = synced {
        return Some(r.clone());
    }

    candidates
        .into_iter()
        .filter(|r| has(&r.plain_lyrics) && same_song(r))
        .min_by(|a, b| foreign(a).cmp(&foreign(b)).then(diff(a).total_cmp(&diff(b))))
        .map(|r| Record { synced_lyrics: None, ..r })
}

/// GETs `{LRCLIB}/{endpoint}` with URL-encoded query parameters.
/// `Ok(None)` means 404 (no such track), or 400: it wants an artist, and a
/// length of at most an hour.
async fn lrclib_get(endpoint: &str, params: &[(&str, &str)]) -> Result<Option<String>, String> {
    let mut cmd = crate::system::async_command("curl");
    cmd.args(["--silent", "--show-error", "--max-time", "15"])
        .args(["--user-agent", USER_AGENT, "--write-out", "\n%{http_code}"]);
    let out = cmd
        .arg(format!("{LRCLIB}/{endpoint}?{}", crate::system::query(params)))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("could not run curl: {e}"))?;

    if !out.status.success() {
        return Err(crate::system::curl_error(&out.stderr));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (body, status) = stdout.rsplit_once('\n').unwrap_or(("", &stdout[..]));
    match status.trim() {
        "200" => Ok(Some(body.to_string())),
        "400" | "404" => Ok(None),
        code => Err(format!("LRCLIB answered HTTP {code}")),
    }
}

// ── Chosen by the listener ───────────────────────────────────────────────────

/// Lyrics that somebody uploaded, to choose from.
#[derive(Debug, Clone)]
pub struct Offer {
    pub title: String,
    pub artist: String,
    pub secs: f64,
    pub synced: bool,
    pub lang: Option<&'static str>,
    /// How they begin.
    pub start: Vec<String>,
    record: Record,
}

impl Offer {
    fn new(record: Record) -> Option<Offer> {
        let lyrics = record.clone().into_lyrics();
        let lines = lyrics.lines()?;
        let mut start: Vec<String> = lines.iter().map(|l| l.text.trim().to_string()).filter(|l| !l.is_empty()).collect();
        // (Songs often begin with the same line twice.)
        start.dedup();
        start.truncate(2);
        Some(Offer {
            title: record.track_name.clone().unwrap_or_default(),
            artist: record.artist_name.clone().unwrap_or_default(),
            secs: record.duration.unwrap_or_default(),
            synced: lyrics.is_synced(),
            lang: language(lines),
            start,
            record,
        })
    }

    /// Timed for a song of this length.
    pub fn fits(&self, secs: f64) -> bool {
        self.synced && (self.secs - secs).abs() <= MAX_DURATION_DIFF
    }
}

/// The song's title and artist without all that YouTube titles have.
fn plain_names(q: &Query) -> (String, String) {
    search_candidates(&q.title, &q.artist).into_iter().next().map_or_else(|| (q.title.clone(), q.artist.clone()), |(artist, title)| (title, artist))
}

/// What to search for, at first.
pub fn search_words(q: &Query) -> String {
    let (title, artist) = plain_names(q);
    format!("{title} {artist}").trim().to_string()
}

/// What LRCLIB has for these words. What is timed for a song of this length
/// comes first, and the words alone last.
pub async fn offers_for(q: Query, words: String) -> Result<Vec<Offer>, String> {
    let ask = |name: &'static str, words: String| async move {
        let Some(body) = lrclib_get("search", &[(name, words.trim())]).await? else { return Ok(Vec::new()) };
        serde_json::from_str::<Vec<Record>>(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))
    };
    let is_first = words == search_words(&q);
    let mut list = ask("q", words).await?;
    // Covers are often there with the first artist's name only.
    if is_first && list.len() < 5 {
        list.extend(ask("track_name", plain_names(&q).0).await?);
    }
    Ok(sorted_offers(list, q.duration.as_secs_f64(), q.hinted()))
}

fn sorted_offers(list: Vec<Record>, secs: f64, own: Option<&str>) -> Vec<Offer> {
    // (The same lyrics are often there for several albums.)
    let mut seen = HashSet::new();
    let mut offers: Vec<Offer> = list.into_iter().filter(|r| seen.insert(r.synced_lyrics.clone().or_else(|| r.plain_lyrics.clone()))).filter_map(Offer::new).collect();
    offers.sort_by_key(|o| (!o.fits(secs), !o.synced, own.is_some() && o.lang != own));
    offers
}

/// These are the song's lyrics from now on, whatever is found later.
pub fn choose(audio: &Path, offer: &Offer) {
    crate::persist::write(|db| db.chosen_lyrics.insert(audio.to_path_buf(), offer.record.clone()));
}

/// The same for a text. `false` if it doesn't look like lyrics.
pub fn choose_text(audio: &Path, text: &str) -> bool {
    let Some(record) = from_pasted(text) else { return false };
    crate::persist::write(|db| db.chosen_lyrics.insert(audio.to_path_buf(), record));
    true
}

/// Lyrics with times (LRC), or only the words.
fn from_pasted(text: &str) -> Option<Record> {
    match from_text(text)? {
        Lyrics::Synced(_) => Some(Record { synced_lyrics: Some(text.into()), ..Record::default() }),
        Lyrics::Plain(lines) if lines.len() >= 3 => Some(Record { plain_lyrics: Some(text.into()), ..Record::default() }),
        _ => None,
    }
}

/// Forgets what was chosen, and what was found: it is looked for again.
pub fn look_again(audio: &Path) {
    crate::persist::write(|db| db.chosen_lyrics.remove(audio));
    clear_cache(audio);
}

// ── Search terms (for the fuzzy fallback) ────────────────────────────────────

/// Words that decorate a YouTube title without being part of the song's name:
/// "Official MV", "[Official Video]", "Lyrics", "4K"…
fn is_decoration(word: &str) -> bool {
    let w: String = word.chars().filter(|c| c.is_alphanumeric() || *c == '/').collect::<String>().to_lowercase();
    matches!(
        w.as_str(),
        "mv" | "m/v" | "pv" | "official" | "music" | "video" | "audio" | "lyric" | "lyrics"
            | "visualizer" | "hd" | "4k" | "8k" | "short"
    )
}

/// "Official Music Video" (or "MV", "Lyrics", "4K"…) at the end of a title.
fn trim_decorations(text: &str) -> String {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    while !words.is_empty() && is_decoration(words[words.len() - 1]) {
        words.pop();
    }
    words.join(" ")
}

/// Leading 【…】 tags that are decorations (`【MV】`), not the artist (`【Ado】`).
fn strip_leading_tags(mut text: &str) -> &str {
    loop {
        let trimmed = text.trim_start();
        let Some(rest) = trimmed.strip_prefix('【') else { break };
        let Some(end) = rest.find('】') else { break };
        if !is_decoration(&rest[..end]) {
            break;
        }
        text = &rest[end + '】'.len_utf8()..];
    }
    text.trim()
}

/// An artist name from a tag, without channel suffixes ("- Topic", "VEVO").
fn clean_artist(artist: &str) -> String {
    let artist = artist.trim();
    let artist = artist.strip_suffix(" - Topic").unwrap_or(artist);
    artist.strip_suffix("VEVO").unwrap_or(artist).trim().to_string()
}

/// `米津玄師 MV「Lemon」` or `鈴木雅之『DADDY ! DADDY ! DO !』…` →
/// (artist before the bracket, title inside). Whichever bracket opens first
/// is the title: `『』` around the song, with the anime's `「」` after it.
fn quoted_title(body: &str) -> Option<(String, String)> {
    let candidates: Vec<(usize, char, char)> = [('『', '』'), ('「', '」')]
        .into_iter()
        .filter_map(|(open, close)| body.find(open).map(|i| (i, open, close)))
        .collect();
    let &(start, open, close) = candidates.iter().min_by_key(|(i, _, _)| *i)?;
    let inner_start = start + open.len_utf8();
    let inner = &body[inner_start..];
    let end = inner.find(close)?;
    let title = inner[..end].trim();
    if title.is_empty() {
        return None;
    }
    let prefix = trim_decorations(body[..start].trim());
    Some((prefix, title.to_string()))
}

/// `ILLIT (아일릿) ‘It’s Me’ Official MV` → (`ILLIT`, `‘It’s Me’ Official MV`):
/// a one-word artist followed by its name in another script in brackets.
fn alias_title(body: &str) -> Option<(String, String)> {
    let i = body.find(['(', '（'])?;
    let prefix = body[..i].trim();
    if prefix.is_empty() || prefix.split_whitespace().count() != 1 {
        return None;
    }
    let open = body[i..].chars().next()?;
    let close = if open == '（' { '）' } else { ')' };
    let rest = &body[i + open.len_utf8()..];
    let end = rest.find(close)?;
    let inner = &rest[..end];
    if !inner.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return None;
    }
    let after = rest[end + close.len_utf8()..]
        .trim()
        .trim_start_matches(['-', '–', '—', '|', '｜', ':', '·'])
        .trim();
    if after.is_empty() {
        return None;
    }
    Some((prefix.to_string(), after.to_string()))
}

/// Contents of `(…)` / `（…）` / `[…]` / `［…］` groups, for titles that carry
/// a translation in brackets: "캐치 캐치 (Catch Catch)" → "Catch Catch".
pub fn bracket_contents(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0u32;
    let mut cur = String::new();
    for c in text.chars() {
        match c {
            '(' | '（' | '[' | '［' => {
                depth += 1;
                cur.clear();
            }
            ')' | '）' | ']' | '］' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 && !cur.trim().is_empty() {
                        out.push(cur.trim().to_string());
                    }
                }
            }
            c if depth > 0 => cur.push(c),
            _ => {}
        }
    }
    out
}

/// A bracketed string usable as an alternative song title: real words, in
/// Latin letters (so not a decoration like "Official Video" or a year), not
/// a long description.
fn usable_alt_title(content: &str) -> Option<String> {
    let cleaned = clean_song(content);
    if cleaned.is_empty() || cleaned.chars().count() > 60 {
        return None;
    }
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() || words.len() > 6 {
        return None;
    }
    let has_letters = cleaned.chars().any(|c| c.is_ascii_alphabetic());
    let all_decorations = words.iter().all(|w| is_decoration(w));
    (has_letters && !all_decorations).then_some(cleaned)
}

/// Earliest description separator: " - ", " – ", " — ", "|", "｜".
fn split_description(text: &str) -> Option<(&str, &str)> {
    let mut best: Option<(usize, usize)> = None;
    for sep in [" - ", " – ", " — "] {
        if let Some(i) = text.find(sep) {
            if best.is_none_or(|(b, _)| i < b) {
                best = Some((i, sep.len()));
            }
        }
    }
    for sep in ["|", "｜"] {
        if let Some(i) = text.find(sep) {
            if best.is_none_or(|(b, _)| i < b) {
                best = Some((i, sep.len()));
            }
        }
    }
    let (i, len) = best?;
    Some((text[..i].trim(), text[i + len..].trim()))
}

/// Whether the part after a dash reads like video description rather than
/// the song's own title: "… | HOYO-MiX Official … Lyrics", "… - Official Video".
fn looks_like_description(tail: &str) -> bool {
    const WORDS: &[&str] = &["official", "mv", "video", "audio", "lyrics", "lyric", "pinyin", "translation", "color", "coded", "eng", "sub"];
    let lower = tail.to_lowercase();
    tail.contains(['|', '｜']) || lower.split_whitespace().any(|w| WORDS.contains(&w.trim_matches(|c: char| !c.is_alphanumeric())))
}

/// The artist named in a `| HOYO-MiX Official …` description segment.
fn pipe_artist(body: &str) -> Option<String> {
    for segment in body.split(['|', '｜']).skip(1) {
        let Some(first) = segment.split_whitespace().next() else { continue };
        let token = first.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
        if token.chars().count() >= 2
            && token.chars().any(|c| c.is_alphabetic())
            && !is_decoration(token)
        {
            return Some(token.to_string());
        }
    }
    None
}

/// Removes decorations, bracketed tags, feature credits and cover labels from
/// a song title: `【Ado】患者A (Patient A)` → `患者A`,
/// `‘It’s Me’ Official MV` → `It's Me`, `DADDY ! DADDY ! DO ! feat. 鈴木愛理`
/// → `DADDY ! DADDY ! DO !`.
pub fn clean_song(raw: &str) -> String {
    // Curly quotes read the same as straight ones in searches.
    let mut kept = String::new();
    let mut depth = 0u32;
    for c in raw.chars() {
        let c = match c {
            '‘' | '’' | '‚' | '‛' | '`' | '´' => '\'',
            '“' | '”' | '„' | '‟' => '"',
            c => c,
        };
        match c {
            '(' | '[' | '【' | '（' | '［' => depth += 1,
            ')' | ']' | '】' | '）' | '］' => depth = depth.saturating_sub(1),
            c if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    // "Title feat. Someone" → "Title"; also drops "Song - Cover".
    for marker in [" feat. ", " ft. ", " featuring ", " cover", " covered by "] {
        // The markers are ASCII, so the byte index found is a char boundary.
        if let Some(i) = kept.as_bytes().windows(marker.len()).position(|w| w.eq_ignore_ascii_case(marker.as_bytes())) {
            kept.truncate(i);
        }
    }
    // Cover labels: Ado's 歌いました ("I sang it") and the usual 歌ってみた.
    let kept = kept.replace("歌いました", " ").replace("歌ってみた", " ");
    let words: Vec<&str> = kept.split_whitespace().collect();
    let mut end = words.len();
    while end > 1 && is_decoration(words[end - 1]) {
        end -= 1;
    }
    let song = words[..end].join(" ");
    song.trim()
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '/' | '|' | '｜' | ':' | '：' | '\'' | '"'))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Plausible (artist, song) pairs to search for, best first, from tags that
/// may come from YouTube, where the artist tag is the channel and the title
/// is decorated. See `search_terms` for the first one.
pub fn search_candidates(title: &str, artist: &str) -> Vec<(String, String)> {
    let original = title.trim();
    let base = clean_artist(artist);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut push = |artist: &str, title: &str| {
        let text = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let (artist, title) = (text(artist), text(title));
        if artist.is_empty() || title.is_empty() {
            return;
        }
        if !out.iter().any(|(a, t)| normalize(a) == normalize(&artist) && normalize(t) == normalize(&title)) {
            out.push((artist, title));
        }
    };

    // Tag artist, and the last name of a "Channel, Artist" tag.
    let mut tag_artists = vec![base.clone()];
    if let Some(last) = base.rsplit(',').next().map(str::trim) {
        if !last.is_empty() && last != base && last.chars().any(|c| c.is_alphabetic()) {
            tag_artists.push(last.to_string());
        }
    }

    let body = strip_leading_tags(original);
    let mut main_artist = base.clone();
    let mut main_body = body.to_string();

    if let Some((prefix, inner)) = quoted_title(body) {
        if !prefix.is_empty() {
            main_artist = prefix;
        }
        main_body = inner;
    } else if let Some((alias, rest)) = alias_title(body) {
        main_artist = alias;
        main_body = rest;
    }

    // Decoration-free title; the original when nothing is left.
    let mut main_title = clean_song(&main_body);
    if main_title.is_empty() {
        main_title = original.to_string();
    }
    let mut alt_titles: Vec<String> = bracket_contents(&main_body)
        .iter()
        .filter_map(|c| usable_alt_title(c))
        .collect();
    alt_titles.retain(|t| normalize(t) != normalize(&main_title));
    alt_titles.dedup();

    // K-pop uploads are often indexed under the Latin title in brackets
    // ("Catch Catch" for "캐치 캐치"), so try that one first for Hangul titles.
    if has_korean(&main_title) {
        alt_titles.reverse();
    }
    let mut titles: Vec<String> = Vec::new();
    if has_korean(&main_title) {
        titles.append(&mut alt_titles);
        titles.push(main_title.clone());
    } else {
        titles.push(main_title.clone());
        titles.append(&mut alt_titles);
    }

    // "Artist - Title" keeps the title's own spelling of the artist (beats
    // channel names like "RickAstleyVEVO"); "Title - Long description | Name
    // Official Lyrics" gives the bare title and the name after the pipe.
    let mut desc_title: Option<String> = None;
    if let Some((head, tail)) = split_description(&main_title) {
        let head_norm = normalize(head);
        if !head_norm.is_empty() && tag_artists.iter().any(|a| normalize(a) == head_norm) {
            push(head, tail);
        } else if looks_like_description(tail) {
            let head_clean = clean_song(head);
            if !head_clean.is_empty() {
                desc_title = Some(head_clean);
            }
        }
    }

    // "Artist - Title" on a label's or a fan's channel.
    let mut named: Option<(String, String)> = None;
    if desc_title.is_none() {
        if let Some((head, tail)) = split_description(&main_title).filter(|(_, t)| !is_version(t)) {
            if !head.is_empty() && !tail.is_empty() {
                named = Some((clean_song(head), clean_song(tail)));
            }
        }
    }

    let mut artist_order: Vec<String> = Vec::new();
    let mut add_artist = |a: &str| {
        if !a.is_empty() && !artist_order.iter().any(|x| normalize(x) == normalize(a)) {
            artist_order.push(a.to_string());
        }
    };
    add_artist(&main_artist);
    if let Some(from_pipe) = pipe_artist(body) {
        add_artist(&from_pipe);
    }
    for a in &tag_artists {
        add_artist(a);
    }

    if let Some(desc) = &desc_title {
        for a in &artist_order {
            push(a, desc);
        }
    }
    for t in &titles {
        for a in &artist_order {
            push(a, t);
        }
    }
    if let Some((a, t)) = &named {
        push(a, t);
    }
    if out.is_empty() {
        out.push((base, original.to_string()));
    }
    out
}

/// Words that tell one recording of a song from another.
const VERSIONS: &[&str] = &[
    "remix", "mix", "live", "acoustic", "ver", "version", "cover", "inst", "instrumental", "edit", "remaster", "remastered", "piano", "demo", "feat", "ft",
    "size", "extended", "sped", "slowed", "nightcore", "karaoke", "off",
];

pub fn is_version(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| VERSIONS.contains(&w.to_lowercase().as_str()))
}

/// How a song downloaded from YouTube is best shown: (title, artist) without
/// the channel's name and the "Official MV" around them, but with what tells
/// versions apart, like "(Live)".
pub fn display_names(title: &str, artist: &str) -> (String, String) {
    let all = search_candidates(title, artist);
    let Some((mut by, mut name)) = all.first().cloned() else { return (title.to_string(), artist.to_string()) };
    let channel = clean_artist(artist);
    // The channel isn't the artist when the title names another one.
    if normalize(&by) == normalize(&channel) {
        if let Some(piped) = pipe_artist(title).filter(|_| !normalize(title).contains(&normalize(&channel))) {
            by = piped;
        } else if let Some((head, tail)) = split_description(&name).filter(|(h, t)| !h.is_empty() && !t.is_empty() && !is_version(t)) {
            (by, name) = (clean_song(head), clean_song(tail));
        }
    }
    for extra in bracket_contents(title).into_iter().filter(|b| is_version(b)) {
        name = format!("{name} ({extra})");
    }
    if by.is_empty() || name.is_empty() { (title.to_string(), artist.to_string()) } else { (name, by) }
}

/// The best (artist, song) to search for from tags that may come from YouTube:
/// `米津玄師 MV「Lemon」` → `Lemon`, `【Ado】患者A (Patient A)` → `患者A`,
/// `Rick Astley - Never Gonna Give You Up (Official Video)` by `RickAstleyVEVO`
/// → `Rick Astley`, `Never Gonna Give You Up`, `YENA (최예나) - 캐치 캐치
/// (Catch Catch) MV` → `YENA`, `Catch Catch`.
#[cfg(test)]
fn search_terms(title: &str, artist: &str) -> (String, String) {
    search_candidates(title, artist).into_iter().next().unwrap_or_else(|| (clean_artist(artist), title.trim().to_string()))
}

/// Lowercase letters and digits only, for loose comparisons.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

// ── Japanese ⇄ romaji ─────────────────────────────────────────────────────────

fn is_japanese_char(c: char) -> bool {
    // Hiragana, katakana, CJK ideographs (incl. extension A), half-width kana.
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}')
}

/// How texts in other scripts are spelled in Latin letters, for the search.
/// Kanji are read both the Japanese and the Chinese way: a name alone
/// doesn't tell which it is. Downloads nothing.
pub async fn spell(texts: &[String]) -> Vec<Vec<String>> {
    // (Few enough at a time for the pipes to the programs that read them.)
    const AT_ONCE: usize = 200;
    let mut out = vec![Vec::new(); texts.len()];
    let those = |f: &dyn Fn(&str) -> bool| (0..texts.len()).filter(|i| f(&texts[*i])).collect::<Vec<usize>>();
    let lines = |which: &[usize]| which.iter().map(|i| LyricLine { time: Duration::ZERO, text: texts[*i].replace('\n', " ") }).collect::<Vec<_>>();

    for some in those(&|t| t.chars().any(is_japanese_char)).chunks(AT_ONCE) {
        for (i, l) in some.iter().zip(romanize(lines(some), false).await.unwrap_or_default()) {
            out[*i].push(l.text);
        }
    }
    let korean = those(&|t| t.chars().any(lang::is_hangul));
    for (i, l) in korean.iter().zip(romanize_korean(lines(&korean))) {
        out[*i].push(l.text);
    }
    if lang::downloaded("zh").is_some() {
        let chinese = those(&|t| t.chars().any(lang::is_han) && !t.chars().any(lang::is_kana));
        let read = lang::pinyin(&chinese.iter().map(|i| texts[*i].clone()).collect::<Vec<_>>()).await.unwrap_or_default();
        for (i, l) in chinese.iter().zip(read) {
            out[*i].push(lang::spell_out(&l));
        }
    }
    for i in those(&|t| t.chars().any(|c| matches!(c, '\u{370}'..='\u{58f}' | '\u{10a0}'..='\u{10ff}'))) {
        if let Some(l) = lang::detect(&texts[i]).filter(|l| matches!(lang::reader(l), Reader::Letters)) {
            out[i].extend(lang::transliterate(l, &texts[i..=i]));
        }
    }
    out
}

/// The lines of a song's lyrics that are on disk already.
pub fn known_lines(audio: &Path) -> Vec<String> {
    let chosen = chosen_record(audio).map(Record::into_lyrics);
    let own = || std::fs::read_to_string(audio.with_extension("lrc")).ok().or_else(|| embedded_lyrics(audio)).and_then(|t| from_text(&t));
    let kept = || {
        ["ja", "ko", ""].iter().find_map(|kind| {
            let record: Record = serde_json::from_str(&std::fs::read_to_string(cache_file(audio, kind)).ok()?).ok()?;
            Some(record.into_lyrics()).filter(|l| l.lines().is_some())
        })
    };
    let lyrics = chosen.or_else(own).or_else(kept);
    lyrics.as_ref().and_then(|l| l.lines()).unwrap_or_default().iter().map(|l| l.text.clone()).filter(|t| !t.trim().is_empty()).collect()
}

/// Whether text is written in Japanese script: at least 15% of its letters
/// are kana or kanji (lyrics often mix in English words).
fn has_japanese(text: &str) -> bool {
    let (mut letters, mut japanese) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        japanese += is_japanese_char(c) as usize;
    }
    letters > 0 && japanese * 100 >= letters * 15
}

/// Whether text is written in Korean: at least 10% of its letters are Hangul.
fn has_korean(text: &str) -> bool {
    let (mut letters, mut korean) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        korean += lang::is_hangul(c) as usize;
    }
    letters > 0 && korean * 10 >= letters
}

fn joined_text(lines: &[LyricLine]) -> String {
    lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Whether lyrics are Japanese written in romaji: most words split cleanly
/// into Japanese syllables ("ai-shi-te", "ha-ru-ka"), which English words
/// almost never do ("fo-re-ve-r" is left with an "r").
fn lines_look_like_romaji(lines: &[LyricLine]) -> bool {
    let words: Vec<String> = lines
        .iter()
        .flat_map(|l| l.text.split(|c: char| !c.is_alphabetic()))
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect();
    if words.len() < 10 {
        return false;
    }
    let syllabic = words.iter().filter(|w| is_romaji_word(w)).count();
    syllabic * 100 >= words.len() * 75
}

/// Hepburn syllables: an optional consonant (or "ch"/"sh"/"ts"), an optional
/// "y", then a vowel; a syllable-final "n"; or the first half of a doubled
/// consonant ("kk", "tt", "tch").
fn is_romaji_word(word: &str) -> bool {
    const VOWELS: &str = "aiueoāīūēō";
    const CONSONANTS: &str = "kgsztdnhbpmrwfjy";
    let c: Vec<char> = word.chars().collect();
    let vowel = |i: usize| c.get(i).is_some_and(|ch| VOWELS.contains(*ch));
    let mut i = 0;
    while i < c.len() {
        if vowel(i) {
            i += 1;
            continue;
        }
        // Syllable-final ん: "n" not followed by a vowel or "y".
        if c[i] == 'n' && !vowel(i + 1) && c.get(i + 1) != Some(&'y') {
            i += 1;
            continue;
        }
        // Doubled consonant (っ): "kk", "ss", "tt", "pp", and "tch".
        if c.get(i + 1) == Some(&c[i]) && "kstpgdbzjfhm".contains(c[i])
            || (c[i] == 't' && c.get(i + 1) == Some(&'c'))
        {
            i += 1;
            continue;
        }
        let mut j = i;
        let pair: String = c[i..(i + 2).min(c.len())].iter().collect();
        if ["ch", "sh", "ts"].contains(&pair.as_str()) {
            j += 2;
        } else if CONSONANTS.contains(c[i]) {
            j += 1;
        } else {
            return false;
        }
        if c.get(j) == Some(&'y') && c[i] != 'y' {
            j += 1;
        }
        if !vowel(j) {
            return false;
        }
        i = j + 1;
    }
    true
}

/// Romaji for Japanese lyrics, keeping each line's timing: MeCab's dictionary
/// turns kanji into kana (it reads them in context) and puts spaces between
/// the words; kana have one spelling each.
async fn romanize(lines: Vec<LyricLine>, fetch: bool) -> Result<Vec<LyricLine>, String> {
    // Each space-separated part is read on its own.
    let parts: Vec<Vec<&str>> = lines.iter().map(|l| l.text.split(' ').collect()).collect();
    let flat: Vec<&str> = parts.iter().flatten().copied().collect();
    let mut words = read_words(&flat, fetch).await?.into_iter();
    let texts = parts.iter().map(|p| {
        let words = p.iter().map(|part| {
            let words = words.next().unwrap_or_default();
            // English stays as written: MeCab takes "ain't" apart.
            if part.chars().any(is_japanese_char) { mecab_kana(&words) } else { part.to_string() }
        });
        tidy_romaji(&crate::japanese::romaji(&words.collect::<Vec<_>>().join(" ")))
    });
    let texts: Vec<String> = texts.collect();
    Ok(lines.into_iter().zip(texts).map(|(l, text)| LyricLine { time: l.time, text }).collect())
}

// ── Furigana ──────────────────────────────────────────────────────────────────

/// A piece of a lyric line; kanji pieces carry their reading (furigana).
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Ruby {
    pub text: String,
    pub reading: Option<String>,
}

fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '々' | 'ヶ')
}

/// Furigana for each line. A line comes back as a single plain piece when its
/// reading can't be lined up with the text: the Japanese itself is never
/// changed, at worst a reading is missing.
async fn furigana(lines: Vec<String>) -> Result<Vec<Vec<Ruby>>, String> {
    // Each space-separated part is read on its own, and the parts are joined
    // back with spaces.
    let parts: Vec<Vec<&str>> = lines.iter().map(|l| l.split(' ').collect()).collect();
    let flat: Vec<&str> = parts.iter().flatten().copied().collect();
    let analysed = read_words(&flat, true).await?.into_iter().zip(&flat).map(|(part, written)| {
        let mut written = written.chars();
        part.into_iter()
            .flat_map(|w| match w.reading {
                Some(r) if w.surface.chars().any(is_kanji) => align(&w.surface, &r.replace(' ', "")),
                _ => vec![Ruby { text: w.surface, reading: None }],
            })
            // As written, if it was read the usual way (`usual_kana`).
            .map(|r| Ruby { text: written.by_ref().take(r.text.chars().count()).collect(), ..r })
            .collect::<Vec<_>>()
    });
    let mut analysed = analysed.collect::<Vec<_>>().into_iter();

    Ok(lines
        .iter()
        .zip(&parts)
        .map(|(line, line_parts)| {
            let mut pieces: Vec<Ruby> = Vec::new();
            for i in 0..line_parts.len() {
                if i > 0 {
                    pieces.push(Ruby { text: " ".into(), reading: None });
                }
                pieces.extend(analysed.next().unwrap_or_default());
            }
            // Anything lost or changed on the way: no furigana for this line
            // rather than misplaced ones.
            let rebuilt: String = pieces.iter().map(|p| p.text.as_str()).collect();
            if rebuilt == *line { merge_plain(pieces) } else { vec![Ruby { text: line.clone(), reading: None }] }
        })
        .collect())
}

/// One word as MeCab splits a line.
#[derive(Debug, Clone, PartialEq)]
struct Word {
    surface: String,
    /// Dictionary reading in hiragana; `None` for words MeCab doesn't know
    /// (English, names, symbols).
    reading: Option<String>,
    /// Part of speech and its first subdivision, as in IPAdic (動詞, 自立).
    pos: (String, String),
}

/// The words of each of `parts` (which hold no spaces). `fetch`: the
/// dictionary may be downloaded, if it isn't there yet.
async fn read_words(parts: &[&str], fetch: bool) -> Result<Vec<Vec<Word>>, String> {
    let dictionary = crate::japanese::dictionary(fetch).await?;
    let parts: Vec<String> = parts.iter().map(|p| usual_kana(p)).collect();
    let read = move || parts.iter().map(|p| mend(dictionary.split(p).into_iter().map(|(word, note, known)| Word::new(word, note, known)).collect())).collect();
    tokio::task::spawn_blocking(read).await.map_err(|e| e.to_string())
}

impl Word {
    /// `note`: what the dictionary says, separated by commas.
    fn new(surface: &str, note: &str, known: bool) -> Self {
        let part = |i| note.split(',').nth(i).unwrap_or("");
        // Words it can't read come back as they are (磊々 as 々).
        let kana = |c: char| is_kana(c) || c == 'ー';
        let reading = Some(to_hiragana(part(7))).filter(|r| known && !r.is_empty() && r.chars().all(kana));
        Word { surface: surface.into(), reading, pos: (part(0).into(), part(1).into()) }
    }
}

/// Words MeCab's dictionary lacks, takes apart, or reads as they are hardly
/// ever sung. Spaces are for the romaji.
const READINGS: &[(&str, &str)] = &[
    ("行っ", "いっ"), ("眩し", "まぶし"), ("被っ", "かぶっ"), ("歪ん", "ゆがん"), ("嗄れ", "かれ"), ("潜り抜け", "くぐりぬけ"), ("弾け飛ん", "はじけ とん"),
    ("疾っくの疾う", "とっく の とう"), ("疾っく", "とっく"), ("疾る", "はしる"), ("燥げ", "はしゃげ"), ("燥ぐ", "はしゃぐ"), ("燥い", "はしゃい"), ("燥ぎ", "はしゃぎ"),
    ("揺蕩う", "たゆたう"), ("揺蕩い", "たゆたい"), ("揺蕩っ", "たゆたっ"), ("紛れ", "まぎれ"), ("憐み", "あわれみ"), ("御出まし", "おでまし"), ("裏切り合い", "うらぎりあい"),
    ("伽藍洞", "がらんどう"), ("八艘飛び", "はっそう とび"), ("十色", "といろ"), ("随に", "まにまに"), ("青藍", "せいらん"), ("磊々落々", "らいらい らくらく"), ("日の丸印", "ひのまるじるし"),
    ("二枚刃", "にまいば"), ("蛇腹刃", "じゃばらば"), ("鳴呼", "ああ"), ("心の臓", "しん の ぞう"), ("一丁前", "いっちょうまえ"), ("相も変わら", "あい も かわら"), ("気儘", "きまま"),
    ("1人", "ひとり"), ("１人", "ひとり"), ("2人", "ふたり"), ("２人", "ふたり"), ("仄暗い", "ほのぐらい"), ("水面", "みなも"), ("最底", "さいてい"), ("後の祭", "あと の まつり"),
    ("小部屋", "こべや"), ("未来等", "みらい など"), ("蛍光燈", "けいこうとう"), ("満員御礼", "まんいん おんれい"), ("恩着せがましい", "おんきせがましい"), ("クソくらえ", "クソくらえ"), ("笑", "わら"), ("口塞げ", "くち ふさげ"),
];

/// Single characters MeCab takes for the end of the word before, as in
/// 会場, where a verb or particle stands before them: 踏み場 is ふみば.
const NOT_ENDINGS: &[(&str, &str)] = &[("場", "ば"), ("都", "みやこ"), ("心", "こころ"), ("色", "いろ")];

/// Puts MeCab's most common slips right.
fn mend(words: Vec<Word>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let known = (1..=(words.len() - i).min(6)).rev().find_map(|n| {
            let text: String = words[i..i + n].iter().map(|w| w.surface.as_str()).collect();
            READINGS.iter().find(|(t, _)| *t == text).map(|(_, reading)| (n, text, *reading))
        });
        if let Some((n, surface, reading)) = known {
            let pos = match &words[i + n - 1].pos {
                pos if n == 1 => pos.clone(),
                (verb, _) if verb == "動詞" => (verb.clone(), "自立".into()),
                _ => ("名詞".into(), "一般".into()),
            };
            out.push(Word { surface, reading: Some(reading.into()), pos });
            i += n;
            continue;
        }
        let mut w = words[i].clone();
        i += 1;
        let after_noun = out.last().is_some_and(|p| p.pos.0 == "名詞");
        if w.pos.1 == "接尾" && !after_noun {
            if let Some((_, reading)) = NOT_ENDINGS.iter().find(|(t, _)| *t == w.surface) {
                w.reading = Some(reading.to_string());
                if w.surface != "場" {
                    w.pos.1 = "一般".into();
                }
            }
        }
        // 金 alone is money; next to 銀, gold.
        if w.surface == "金" && w.pos.1 == "一般" && !words.iter().any(|o| o.surface.contains('銀')) {
            w.reading = Some("かね".into());
        }
        // 身体を is からだを; on its own it is just as often しんたい.
        if w.surface == "身体" && words.get(i).is_some_and(|n| n.pos.0 == "助詞") {
            w.reading = Some("からだ".into());
        }
        // No word starts with a small kana: すっげ + ぇすっげ is すっげぇ + すっげ.
        if let Some(before) = out.last_mut().filter(|b| !b.surface.chars().any(is_kanji)) {
            let mut small: usize = w.surface.chars().take_while(|c| "ゃゅょぁぃぅぇぉャュョァィゥェォ".contains(*c)).map(char::len_utf8).sum();
            if small > 0 {
                // ゃっちゃ is ゃっ + ちゃ, but って is a word.
                let rest = &w.surface[small..];
                if rest.starts_with(['っ', 'ッ']) && !rest.starts_with("って") {
                    small += 'っ'.len_utf8();
                }
                before.surface.push_str(&w.surface[..small]);
                before.reading = None;
                w.surface.drain(..small);
                w.reading = None;
                // The rest may be the same word again, and again.
                let again = before.clone();
                while w.surface.starts_with(&again.surface) {
                    w.surface.drain(..again.surface.len());
                    out.push(again.clone());
                }
            }
        }
        if !w.surface.is_empty() {
            out.push(w);
        }
    }
    out
}

/// Lyrics that write katakana where hiragana belongs (山ニ登リ海ヲ見ル) are
/// read as if they were written the usual way.
fn usual_kana(part: &str) -> String {
    let c: Vec<char> = part.chars().collect();
    let between = |w: &[char]| is_kanji(w[0]) && "ニノヲハモガトヘ".contains(w[1]) && is_kanji(w[2]);
    if c.windows(3).any(between) && !c.iter().any(|c| ('ぁ'..='ん').contains(c)) { to_hiragana(part) } else { part.to_string() }
}

fn to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            c => c,
        })
        .collect()
}

/// A line in kana, with the dictionary's readings in place of kanji
/// and spaces between words: verb and adjective endings stay on their word
/// (愛して → あいして), particles stand alone (星空を → ほしぞら を).
fn mecab_kana(words: &[Word]) -> String {
    let mut out = String::new();
    let mut before: Option<&Word> = None;
    for w in words {
        let surface = w.surface.as_str();
        let (pos, sub) = (w.pos.0.as_str(), w.pos.1.as_str());
        // Particles are written as sung: は "wa", へ "e", を "o". The greeting
        // こんにちは keeps a particle-like は that is also sung "wa".
        let particle = match (pos, surface) {
            ("助詞", "は") => Some("わ"),
            ("助詞", "へ") => Some("え"),
            ("助詞", "を") => Some("お"),
            (_, "こんにちは") => Some("こんにちわ"),
            (_, "こんばんは") => Some("こんばんわ"),
            _ => None,
        };
        let text = match particle {
            Some(kana) => kana,
            None => match &w.reading {
                Some(r) if surface.chars().any(is_kanji) => r.as_str(),
                _ => surface,
            },
        };
        // Auxiliaries stay on their word: 愛してる (愛し + てる), 行ってしまう;
        // particles attach only when they are part of the verb (て, で, ちゃ…).
        // The words for "is" stand alone, 夢だ "yume da", 夢である "yume de
        // aru", but not in 飲んだ "nonda" and やだ "yada".
        let prev = before.map_or(("", ""), |b| (b.pos.0.as_str(), b.surface.as_str()));
        let verb = prev.0 == "動詞";
        let is = matches!(surface, "です" | "でし" | "でしょ" | "らしい" | "らしく" | "らしかっ")
            || (matches!(surface, "だ" | "だっ" | "だろ" | "で" | "な" | "なら") && !(verb && prev.1.ends_with(['ん', 'い'])) && prev.1 != "や")
            || prev == ("助動詞", "で");
        let attaches = (pos == "助動詞" && !is)
            || (pos == "動詞" && (sub == "非自立" || sub == "接尾"))
            || (pos == "助詞" && sub == "接続助詞" && (matches!(surface, "て" | "で" | "ちゃ" | "ば") || (surface == "じゃ" && verb)))
            || (pos == "名詞" && (sub == "接尾" || (surface == "ん" && sub == "非自立")))
            || prev.0 == "接頭詞";
        if !out.is_empty() && !attaches {
            out.push(' ');
        }
        out.push_str(text);
        before = Some(w);
    }
    out
}

/// Splits a reading over the kanji of `base`, using its kana as anchors:
/// `光る`+`ひかる` → 光(ひか) る; `取り出す`+`とりだす` → 取(と) り 出(だ) す.
fn align(base: &str, reading: &str) -> Vec<Ruby> {
    let hira = |c: char| match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        c => c,
    };
    let mut runs: Vec<(bool, String)> = Vec::new();
    for c in base.chars() {
        let kanji = is_kanji(c);
        match runs.last_mut() {
            Some((k, s)) if *k == kanji => s.push(c),
            _ => runs.push((kanji, c.to_string())),
        }
    }
    let r: Vec<char> = reading.chars().map(hira).collect();
    let unaligned = || vec![Ruby { text: base.to_string(), reading: None }];

    let mut pieces = Vec::new();
    let mut pos = 0;
    for (i, (kanji, text)) in runs.iter().enumerate() {
        if !kanji {
            let kana: Vec<char> = text.chars().map(hira).collect();
            if r.get(pos..pos + kana.len()) != Some(&kana[..]) {
                return unaligned();
            }
            pos += kana.len();
            pieces.push(Ruby { text: text.clone(), reading: None });
            continue;
        }
        let end = match runs.get(i + 1) {
            None => r.len(),
            Some((_, next)) => {
                let anchor: Vec<char> = next.chars().map(hira).collect();
                let last = r.len().saturating_sub(anchor.len());
                // The word's own ending is the end of its reading: 随に is まにま + に.
                let first = if i + 2 == runs.len() { last.max(pos + 1) } else { pos + 1 };
                match (first..=last).find(|&j| r[j..j + anchor.len()] == anchor[..]) {
                    Some(j) => j,
                    None => return unaligned(),
                }
            }
        };
        if end <= pos {
            return unaligned();
        }
        pieces.push(Ruby { text: text.clone(), reading: Some(r[pos..end].iter().collect()) });
        pos = end;
    }
    if pos == r.len() { pieces } else { unaligned() }
}

/// Joins neighbouring pieces without readings.
fn merge_plain(pieces: Vec<Ruby>) -> Vec<Ruby> {
    let mut out: Vec<Ruby> = Vec::new();
    for p in pieces {
        match out.last_mut() {
            Some(last) if last.reading.is_none() && p.reading.is_none() => last.text.push_str(&p.text),
            _ => out.push(p),
        }
    }
    out
}

/// Romaji for Japanese lyrics, a line for each. People's romaji beats a
/// dictionary's, so where a romaji upload on LRCLIB has the line, its words
/// are used.
async fn romaji(q: Query, lines: Vec<LyricLine>) -> Result<Vec<String>, String> {
    let ours = romanize(lines, true).await?;
    let theirs = if crate::config::get().lyrics_online { find_romaji(&q, &ours).await } else { None };
    let lines = match theirs.as_ref().and_then(Lyrics::lines) {
        Some(theirs) => {
            let words: Vec<String> = theirs.iter().map(|l| l.text.clone()).collect();
            retime(&ours, &ours, theirs, &words)
        }
        None => ours,
    };
    Ok(lines.into_iter().map(|l| tidy_spacing(&l.text)).collect())
}

/// `primary`'s timing with `alt`'s words: each primary line takes the text of
/// the alt line it matches, comparing both in romaji (`primary_romaji` and
/// `alt_romaji` are the same lines romanised), in order, so a repeated chorus
/// pairs up chorus by chorus. A primary line without a counterpart keeps
/// `fallback`'s line (the same timing, so nothing drifts); alt lines without
/// one are dropped, as there is no time to show them at.
fn retime(primary: &[LyricLine], fallback: &[LyricLine], alt: &[LyricLine], alt_romaji: &[String]) -> Vec<LyricLine> {
    let ours: Vec<_> = fallback.iter().map(|l| line_grams(&l.text)).collect();
    let theirs: Vec<_> = alt_romaji.iter().map(|t| line_grams(t)).collect();
    let score = |i: usize, j: usize| {
        let (a, b) = (&ours[i], &theirs[j]);
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let s = 2.0 * a.intersection(b).count() as f32 / (a.len() + b.len()) as f32;
        if s >= 0.35 { s } else { 0.0 }
    };
    // Best in-order pairing (like a diff, weighted by similarity).
    let (n, m) = (primary.len(), alt.len().min(alt_romaji.len()));
    let mut best = vec![vec![0.0f32; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            let pair = match score(i - 1, j - 1) { s if s > 0.0 => best[i - 1][j - 1] + s, _ => 0.0 };
            best[i][j] = best[i - 1][j].max(best[i][j - 1]).max(pair);
        }
    }
    let mut text: Vec<Option<&str>> = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        let s = score(i - 1, j - 1);
        if s > 0.0 && best[i][j] == best[i - 1][j - 1] + s {
            text[i - 1] = Some(&alt[j - 1].text);
            i -= 1;
            j -= 1;
        } else if best[i][j] == best[i - 1][j] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    primary
        .iter()
        .zip(fallback)
        .zip(text)
        .map(|((p, f), t)| LyricLine { time: p.time, text: t.unwrap_or(&f.text).to_string() })
        .collect()
}

/// Every 3-letter run of one line's romaji, normalised like `romaji_grams`.
fn line_grams(text: &str) -> HashSet<String> {
    let chars: Vec<char> = romaji_letters(text).chars().collect();
    chars.windows(3).map(|w| w.iter().collect()).collect()
}

/// A synced romaji upload for this track, checked against `ours` (the dictionary's
/// rough romaji of the same lyrics) so that an English translation, or
/// another song of the same length, is never taken for it. Cached on disk.
async fn find_romaji(q: &Query, ours: &[LyricLine]) -> Option<Lyrics> {
    let cache = cache_file(&q.path, "romaji");
    if let Some(r) = std::fs::read_to_string(&cache).ok().and_then(|s| serde_json::from_str::<Record>(&s).ok()) {
        return (!r.synced_lyrics.as_deref().is_some_and(machine_made)).then(|| r.into_lyrics());
    }
    let secs = q.duration.as_secs_f64();
    // Romaji uploads are usually titled in romaji, so also ask with the
    // reading of the title, and try the top cleaned-up readings of the tags.
    let mut queries = Vec::new();
    for (artist, title) in search_candidates(&q.title, &q.artist).into_iter().take(2) {
        queries.push(format!("{artist} {title}"));
        if has_japanese(&format!("{artist} {title}")) {
            let names = vec![
                LyricLine { time: Duration::ZERO, text: artist.clone() },
                LyricLine { time: Duration::ZERO, text: title.clone() },
            ];
            if let Ok(r) = romanize(names, true).await {
                queries.push(format!("{} {}", r[0].text, r[1].text));
            }
        }
    }
    queries.dedup();
    let reference = romaji_grams(&ours.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"));
    let mut candidates: Vec<Record> = Vec::new();
    for query in &queries {
        if let Ok(Some(body)) = lrclib_get("search", &[("q", query.trim())]).await {
            candidates.extend(serde_json::from_str::<Vec<Record>>(&body).unwrap_or_default());
        }
    }
    let romaji = candidates
        .into_iter()
        .filter(|r| {
            r.synced_lyrics.as_deref().is_some_and(|s| {
                !has_japanese(s) && !machine_made(s) && shared_share(&reference, &romaji_grams(s)) >= 0.3
            })
        })
        .collect();
    let found = check_timing(pick(romaji, secs, "", None)?, secs);
    found.synced_lyrics.as_ref()?;
    store(&cache, &found);
    Some(found.into_lyrics())
}

/// Romaji from a converter, which is no better than ours. People write "ii"
/// and "ou" where those write "ī" and "ō".
fn machine_made(romaji: &str) -> bool {
    romaji.to_lowercase().contains(['ā', 'ī', 'ū', 'ē', 'ō'])
}

/// Every 5-letter run of the romaji, ignoring spaces and spelling variants
/// ("tōi", "toui" and "tooi" all read "toi"), so run-together words
/// still match a person's spaced-out ones.
fn romaji_grams(text: &str) -> HashSet<String> {
    let chars: Vec<char> = romaji_letters(text).chars().collect();
    chars.windows(5).map(|w| w.iter().collect()).collect()
}

/// Lowercase letters only, LRC timestamps dropped, long vowels shortened.
fn romaji_letters(text: &str) -> String {
    let letters: String = text
        .lines()
        .map(|l| l.rsplit(']').next().unwrap_or(l))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .map(|c| match c { 'ā' => 'a', 'ī' => 'i', 'ū' => 'u', 'ē' => 'e', 'ō' => 'o', c => c })
        .collect();
    ["ou", "oo", "uu", "aa", "ii", "ee"]
        .iter()
        .fold(letters, |t, long| t.replace(long, &long[..1]))
}

/// Share of `reference`'s fragments that also appear in `other`.
fn shared_share(reference: &HashSet<String>, other: &HashSet<String>) -> f32 {
    if reference.is_empty() {
        return 0.0;
    }
    reference.intersection(other).count() as f32 / reference.len() as f32
}

/// "( nee )" becomes "(nee)", "kodesho（nee）" "kodesho (nee)", and "aa ." "aa.".
/// Quotation marks sit on their words the same way.
fn tidy_spacing(line: &str) -> String {
    let spaced = line.replace(['(', '（'], " ( ").replace([')', '）'], " ) ").replace('“', " “ ").replace('”', " ” ");
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = words.replace("( ", "(").replace(" )", ")").replace("“ ", "“").replace(" ”", "”");
    for mark in [",", ".", "!", "?"] {
        out = out.replace(&format!(" {mark}"), mark);
    }
    out.replace(") ~", ")~")
}

/// One space between words, and none before a mark.
fn tidy_romaji(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",").replace(" !", "!").replace(" ?", "?")
}

// ── Korean (Hangul → romaja) ──────────────────────────────────────────────────

/// Revised Romanization of Hangul lyrics, keeping each line's timing. The
/// rules are an algorithm, so no dictionary or external tool is needed.
fn romanize_korean(lines: Vec<LyricLine>) -> Vec<LyricLine> {
    lines.into_iter().map(|l| LyricLine { time: l.time, text: hangul_to_romaja(&l.text) }).collect()
}

const INITIAL: [&str; 19] =
    ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
const MEDIAL: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we",
    "wi", "yu", "eu", "ui", "i",
];
const FINAL: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p", "t",
    "t", "ng", "t", "t", "k", "t", "p", "t",
];

fn decompose_hangul(c: char) -> Option<(usize, usize, usize)> {
    let code = c as u32;
    if !(0xAC00..=0xD7A3).contains(&code) {
        return None;
    }
    let idx = (code - 0xAC00) as usize;
    Some((idx / 588, (idx % 588) / 28, idx % 28))
}

/// A final consonant before a vowel moves to the start of the next syllable
/// (liaison): the final left behind, and the consonant that moves.
/// 닭이 → 달기 (dal-gi), 값이 → 갑시 (gap-si), 있어 → 이써 (isseo).
fn liaison(fin: usize) -> (usize, &'static str) {
    match fin {
        1 => (0, "g"),
        2 => (0, "kk"),
        3 => (1, "s"),
        4 => (0, "n"),
        5 => (4, "j"),
        6 => (4, ""),
        7 => (0, "d"),
        8 => (0, "r"),
        9 => (8, "g"),
        10 => (8, "m"),
        11 => (8, "b"),
        12 => (8, "s"),
        13 => (8, "t"),
        14 => (8, "p"),
        15 => (0, "r"),
        16 => (0, "m"),
        17 => (0, "b"),
        18 => (17, "s"),
        19 => (0, "s"),
        20 => (0, "ss"),
        21 => (21, ""),
        22 => (0, "j"),
        23 => (0, "ch"),
        24 => (0, "k"),
        25 => (0, "t"),
        26 => (0, "p"),
        27 => (0, ""),
        _ => (0, ""),
    }
}

/// A final consonant before ㄴ/ㅁ (or ㄹ) takes the nasal sound of that
/// syllable: 합니다 → hamnida, 국립 → gungnip.
fn nasal_final(fin: usize) -> usize {
    match fin {
        1 | 2 | 3 | 9 | 24 => 21, // ㄱ → ng
        17 | 18 | 26 | 14 => 16,  // ㅂ → m
        7 | 19 | 20 | 22 | 23 | 25 | 27 => 4, // ㄷ → n
        other => other,
    }
}

/// Hangul text in Revised Romanization, with the common sound changes
/// (liaison, nasalization, ㄴ+ㄹ → ll, ㄹ after a consonant → nn).
fn hangul_to_romaja(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let syl: Vec<Option<(usize, usize, usize)>> = chars.iter().map(|&c| decompose_hangul(c)).collect();
    let mut out = String::with_capacity(text.len() * 2);
    let mut moved_onset: Option<&'static str> = None;
    let mut prev_final = 0usize;
    for i in 0..chars.len() {
        let Some((init, med, fin)) = syl[i] else {
            out.push(chars[i]);
            moved_onset = None;
            prev_final = 0;
            continue;
        };
        let mut kept_fin = fin;
        let mut moved: Option<&'static str> = None;
        if fin != 0 {
            match syl.get(i + 1).copied().flatten().map(|(ni, _, _)| ni) {
                Some(11) => {
                    let (left, moved_to) = liaison(fin);
                    kept_fin = left;
                    moved = Some(moved_to);
                }
                Some(5) if fin == 4 => kept_fin = 8, // ㄴ + ㄹ → ll (신라 silla)
                Some(5) | Some(2) | Some(6) => kept_fin = nasal_final(fin), // before ㄹ, ㄴ, ㅁ
                _ => {}
            }
        }
        let onset = match moved_onset.take() {
            Some(o) => o,
            None if init == 5 => match prev_final {
                0 => "r",
                4 | 8 => "l",
                _ => "n",
            },
            None => INITIAL[init],
        };
        out.push_str(onset);
        out.push_str(MEDIAL[med]);
        out.push_str(FINAL[kept_fin]);
        moved_onset = moved;
        prev_final = kept_fin;
    }
    out
}

/// The Japanese-script lyrics for a track whose lyrics came back in romaji.
/// LRCLIB has far more Japanese uploads than romaji ones. Cached on disk.
async fn find_japanese(q: Query) -> Lyrics {
    let cache = cache_file(&q.path, "ja");
    if let Some(r) = std::fs::read_to_string(&cache).ok().and_then(|s| serde_json::from_str::<Record>(&s).ok()) {
        return r.into_lyrics();
    }
    match fetch_japanese(&q).await {
        Ok(Some(record)) => {
            store(&cache, &record);
            record.into_lyrics()
        }
        Ok(None) => Lyrics::NotFound,
        Err(e) => Lyrics::Error(e),
    }
}

/// The Korean-script lyrics for a track whose lyrics came back in romaja.
/// Cached on disk.
async fn find_korean(q: Query) -> Lyrics {
    let cache = cache_file(&q.path, "ko");
    if let Some(r) = std::fs::read_to_string(&cache).ok().and_then(|s| serde_json::from_str::<Record>(&s).ok()) {
        return r.into_lyrics();
    }
    match fetch_korean(&q).await {
        Ok(Some(record)) => {
            store(&cache, &record);
            record.into_lyrics()
        }
        Ok(None) => Lyrics::NotFound,
        Err(e) => Lyrics::Error(e),
    }
}

/// Share of the non-empty lyric lines that contain Hangul.
fn korean_line_share(lyrics: &str) -> f32 {
    let lines: Vec<&str> = lyrics
        .lines()
        .map(|l| l.rsplit(']').next().unwrap_or(l).trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return 0.0;
    }
    let korean = lines.iter().filter(|l| l.chars().any(lang::is_hangul)).count();
    korean as f32 / lines.len() as f32
}

async fn fetch_korean(q: &Query) -> Result<Option<Record>, String> {
    let secs = q.duration.as_secs_f64();
    let terms = search_candidates(&q.title, &q.artist);
    for (artist, title) in terms.iter().take(3) {
        let query = format!("{artist} {title}");
        let Some(body) = lrclib_get("search", &[("q", query.trim())]).await? else { continue };
        let list: Vec<Record> =
            serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
        let korean: Vec<Record> = list
            .into_iter()
            .filter(|r| korean_line_share(r.synced_lyrics.as_deref().or(r.plain_lyrics.as_deref()).unwrap_or("")) > 0.0)
            .collect();
        if let Some(found) = pick(korean, secs, title, None) {
            return Ok(Some(check_timing(found, secs)));
        }
    }
    // By name alone, for uploads filed under the original artist.
    let mut tried: Vec<String> = Vec::new();
    for (_, title) in &terms {
        let norm = normalize(title);
        if norm.is_empty() || tried.contains(&norm) || tried.len() >= 2 {
            continue;
        }
        tried.push(norm);
        let Some(body) = lrclib_get("search", &[("track_name", title.as_str())]).await? else { continue };
        let list: Vec<Record> =
            serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
        let hangul: Vec<Record> = list
            .into_iter()
            .filter(|r| korean_line_share(r.synced_lyrics.as_deref().or(r.plain_lyrics.as_deref()).unwrap_or("")) >= 0.3)
            .collect();
        if let Some(found) = pick_by_name(hangul, secs, title, false) {
            return Ok(Some(check_timing(found, secs)));
        }
    }
    Ok(None)
}

async fn fetch_japanese(q: &Query) -> Result<Option<Record>, String> {
    let secs = q.duration.as_secs_f64();
    let terms = search_candidates(&q.title, &q.artist);
    let (artist, title) = terms.first().cloned().unwrap_or_else(|| (clean_artist(&q.artist), q.title.trim().to_string()));
    let query = format!("{artist} {title}");
    let Some(body) = lrclib_get("search", &[("q", query.trim())]).await? else {
        return Ok(None);
    };
    let candidates: Vec<Record> =
        serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
    // Some uploads interleave a translation after every line; skip those when
    // a plain Japanese upload exists. English phrases in the song itself
    // still leave well over 60% of lines Japanese.
    let share = |r: &Record| japanese_line_share(r.synced_lyrics.as_deref().or(r.plain_lyrics.as_deref()).unwrap_or(""));
    let japanese: Vec<Record> = candidates.into_iter().filter(|r| share(r) > 0.0).collect();
    let pure: Vec<Record> = japanese.iter().filter(|r| share(r) >= 0.6).cloned().collect();
    if let Some(found) = pick(pure, secs, &title, None).or_else(|| pick(japanese, secs, &title, None)) {
        return Ok(Some(check_timing(found, secs)));
    }
    // Covers are often filed only under the original artist: the song's name
    // alone, keeping only uploads mostly in Japanese script.
    let Some(body) = lrclib_get("search", &[("track_name", title.as_str())]).await? else {
        return Ok(None);
    };
    let candidates: Vec<Record> =
        serde_json::from_str(&body).map_err(|e| format!("unexpected LRCLIB response: {e}"))?;
    let japanese = candidates.iter().filter(|r| share(r) >= 0.6).cloned().collect();
    if let Some(found) = pick_by_name(japanese, secs, &title, true) {
        return Ok(Some(check_timing(found, secs)));
    }

    // Still nothing: the original artist's name, taken from same-name,
    // same-length uploads in romaji (Ado's "Overdose" → "natori"), finds the
    // Japanese uploads filed under it.
    let want = normalize(&title);
    let mut artists: Vec<String> = Vec::new();
    for r in &candidates {
        let romaji = r.synced_lyrics.as_deref().and_then(parse_lrc).is_some_and(|l| lines_look_like_romaji(&l));
        let same_song = normalize(r.track_name.as_deref().unwrap_or("")) == want
            && (r.duration.unwrap_or(f64::MAX) - secs).abs() <= MAX_DURATION_DIFF;
        if let (true, true, Some(artist)) = (romaji, same_song, r.artist_name.as_ref()) {
            if !artists.contains(artist) {
                artists.push(artist.clone());
            }
        }
    }
    for artist in artists.iter().take(2) {
        let query = format!("{artist} {title}");
        let Some(body) = lrclib_get("search", &[("q", query.as_str())]).await? else { continue };
        let more: Vec<Record> = serde_json::from_str(&body).unwrap_or_default();
        let japanese = more.into_iter().filter(|r| share(r) >= 0.6).collect();
        if let Some(found) = pick_by_name(japanese, secs, &title, true) {
            return Ok(Some(check_timing(found, secs)));
        }
    }
    Ok(None)
}

/// Share of the non-empty lyric lines that contain Japanese script.
fn japanese_line_share(lyrics: &str) -> f32 {
    let lines: Vec<&str> = lyrics
        .lines()
        .map(|l| l.rsplit(']').next().unwrap_or(l).trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return 0.0;
    }
    let japanese = lines.iter().filter(|l| l.chars().any(is_japanese_char)).count();
    japanese as f32 / lines.len() as f32
}

// ── Cache ─────────────────────────────────────────────────────────────────────

fn cache_path(audio: &Path) -> PathBuf {
    cache_file(audio, "")
}

/// `<hash>.json`, or `<hash>.<kind>.json` for an alternative version.
fn cache_file(audio: &Path, kind: &str) -> PathBuf {
    let key = fnv1a(audio.as_os_str().as_encoded_bytes());
    let kind = if kind.is_empty() { String::new() } else { format!(".{kind}") };
    crate::system::cache_dir().join(format!("lyrics/{key:016x}{kind}.json"))
}

fn store_cache(audio: &Path, record: &Record) {
    store(&cache_path(audio), record);
}

/// Forgets cached lyrics for a track (its main lookup and alternate scripts).
pub fn clear_cache(audio: &Path) {
    for kind in ["", "romaji", "ja", "ko"] {
        let _ = std::fs::remove_file(cache_file(audio, kind));
    }
}

fn store(path: &Path, record: &Record) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    if let Ok(json) = serde_json::to_string(record) {
        std::fs::write(path, json).ok();
    }
}

/// FNV-1a: a stable hash, so cache file names survive compiler upgrades
/// (std's `DefaultHasher` makes no such promise).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn markers_are_not_sung() {
        let lines = parse_lrc("[00:00.00] [Music]\n[00:26.10]one [two]\n[00:30.00](three)").unwrap();
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["", "one [two]", "(three)"]);
        let plain = plain_lines("[Chorus]\none\n[Verse 2]\ntwo").unwrap();
        assert_eq!(plain.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    }

    #[test]
    fn parses_lrclib_word_synced_lines() {
        let lrc = "[00:18.89] <00:18.89>Paper <00:19.25>boats <00:19.53>drifting\n\
                   [00:22.82] <00:22.82>Down <00:23.23>river";
        let lines = parse_lrc(lrc).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], LyricLine { time: ms(18_890), text: "Paper boats drifting".into() });
        assert_eq!(lines[1].text, "Down river");
    }

    #[test]
    fn handles_metadata_offset_repeats_and_bracketed_text() {
        let lrc = "\u{feff}[ar:Someone]\n[offset:+500]\n\
                   [00:30.00]second\n[00:10.00][01:00.00]chorus\n[00:20.00][oh] yes\n[00:40.00]";
        let lines = parse_lrc(lrc).unwrap();
        let got: Vec<(Duration, &str)> = lines.iter().map(|l| (l.time, l.text.as_str())).collect();
        assert_eq!(
            got,
            vec![
                (ms(9_500), "chorus"),
                (ms(19_500), "[oh] yes"),
                (ms(29_500), "second"),
                (ms(39_500), ""),
                (ms(59_500), "chorus"),
            ]
        );
    }

    #[test]
    fn timestamp_variants() {
        assert_eq!(parse_timestamp("01:02.5"), Some(ms(62_500)));
        assert_eq!(parse_timestamp("01:02.345"), Some(ms(62_345)));
        assert_eq!(parse_timestamp("01:02:50"), Some(ms(62_500)));
        assert_eq!(parse_timestamp("01:02"), Some(ms(62_000)));
        assert_eq!(parse_timestamp("ar:Ado"), None);
        assert_eq!(parse_timestamp("00:-1"), None);
    }

    #[test]
    fn plain_text_is_not_lrc() {
        let lyrics = from_text("Line one\n\n\n\nLine two\n\n").unwrap();
        let Lyrics::Plain(lines) = lyrics else { panic!("expected plain lyrics") };
        let got: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(got, ["Line one", "", "Line two"]);
        assert_eq!(from_text(" \n "), None);
    }

    #[test]
    fn search_terms_from_youtube_tags() {
        let terms = search_terms;
        let pair = |a: &str, s: &str| (a.to_string(), s.to_string());
        assert_eq!(terms("【Ado】患者A (Patient A)", "Ado"), pair("Ado", "患者A"));
        assert_eq!(terms("米津玄師 MV「Lemon」", "米津玄師"), pair("米津玄師", "Lemon"));
        assert_eq!(
            terms("Rick Astley - Never Gonna Give You Up (Official Video) [4K]", "RickAstleyVEVO"),
            pair("Rick Astley", "Never Gonna Give You Up")
        );
        assert_eq!(terms("Song Feat. Someone [MV]", "Band - Topic"), pair("Band", "Song"));
        assert_eq!(terms("Song - Live", "Band"), pair("Band", "Song - Live"));
        assert_eq!(terms("【MV】", "X"), pair("X", "【MV】"));
        // Cover labels (these three songs found no lyrics before).
        assert_eq!(terms("【Ado】Overdose 歌いました", "Ado"), pair("Ado", "Overdose"));
        assert_eq!(terms("【Ado】ラブカ？ 歌いました", "Ado"), pair("Ado", "ラブカ？"));
        assert_eq!(terms("【Ado】罪と罰 歌いました", "Ado"), pair("Ado", "罪と罰"));
        assert_eq!(terms("Some Song (Cover)", "X"), pair("X", "Some Song"));
        assert_eq!(terms("Some Song - Cover", "X"), pair("X", "Some Song"));
        assert_eq!(terms("Some Song covered by Someone", "X"), pair("X", "Some Song"));
        assert_eq!(terms("ある歌 歌ってみた", "X"), pair("X", "ある歌"));
        // YouTube titles with the artist and decorations in different places
        // (these four songs found no lyrics before).
        assert_eq!(terms("ILLIT (아일릿) ‘It’s Me’ Official MV", "HYBE LABELS, ILLIT"), pair("ILLIT", "It's Me"));
        assert_eq!(terms("YENA (최예나) - 캐치 캐치 (Catch Catch) MV", "STONE MUSIC"), pair("YENA", "Catch Catch"));
        assert_eq!(
            terms("【MV】鈴木雅之『DADDY ! DADDY ! DO ! feat. 鈴木愛理』TVアニメ「かぐや様」OP主題歌", "Sony Music Japan"),
            pair("鈴木雅之", "DADDY ! DADDY ! DO !")
        );
        let original = "Original Me (原色) - Astra Yao Ultimate Song | HOYO-MiX Official Chinese Pinyin English Lyrics";
        let found = search_candidates(original, "Yxelixi");
        assert!(found.contains(&pair("HOYO-MiX", "Original Me")));
        assert_eq!(found[0], pair("Yxelixi", "Original Me"));
    }

    #[test]
    fn youtube_titles_are_shown_as_songs() {
        for (title, channel, name, artist) in [
            ("【Ado】うっせぇわ", "Ado", "うっせぇわ", "Ado"),
            ("【Ado】患者A (Patient A)", "Ado", "患者A", "Ado"),
            ("【Ado】Overdose 歌いました", "Ado", "Overdose", "Ado"),
            ("「千本桜」ver. Ado (Limited Special Track)", "Ado", "千本桜", "Ado"),
            ("ILLIT (아일릿) ‘It’s Me’ Official MV", "HYBE LABELS, ILLIT", "It's Me", "ILLIT"),
            ("YENA (최예나) - 캐치 캐치 (Catch Catch) MV", "STONE MUSIC", "Catch Catch", "YENA"),
            ("【MV】鈴木雅之『DADDY ! DADDY ! DO ! feat. 鈴木愛理』TVアニメ「かぐや様」OP主題歌", "Sony Music Japan", "DADDY ! DADDY ! DO !", "鈴木雅之"),
            ("Original Me (原色) - Astra Yao Ultimate Song | HOYO-MiX Official Chinese Pinyin English Lyrics", "Yxelixi", "Original Me", "HOYO-MiX"),
            ("Paradisus-Paradoxum", "Myth & Roid", "Paradisus-Paradoxum", "Myth & Roid"),
            ("Rick Astley - Never Gonna Give You Up (Official Video) [4K]", "RickAstleyVEVO", "Never Gonna Give You Up", "Rick Astley"),
            ("Some Artist - Some Song [Label Release]", "A Label", "Some Song", "Some Artist"),
            ("Some Song (Acoustic Live) [Official Video]", "Some Artist", "Some Song (Acoustic Live)", "Some Artist"),
            ("Some Song - Live", "Some Artist", "Some Song - Live", "Some Artist"),
        ] {
            assert_eq!(display_names(title, channel), (name.to_string(), artist.to_string()), "{title}");
        }
    }

    #[test]
    fn romanises_korean_by_rule() {
        assert_eq!(hangul_to_romaja("사랑해"), "saranghae");
        assert_eq!(hangul_to_romaja("안녕하세요"), "annyeonghaseyo");
        // Liaison, nasalization and the ㄴ+ㄹ / double ㄹ changes.
        assert_eq!(hangul_to_romaja("있어요"), "isseoyo");
        assert_eq!(hangul_to_romaja("한국어"), "hangugeo");
        assert_eq!(hangul_to_romaja("합니다"), "hamnida");
        assert_eq!(hangul_to_romaja("신라"), "silla");
        assert_eq!(hangul_to_romaja("빨리"), "ppalli");
        // Non-Hangul is left as it is, and timing is kept.
        let lines = vec![LyricLine { time: Duration::from_secs(5), text: "Oh-oh, 별빛".into() }];
        assert_eq!(romanize_korean(lines)[0].text, "Oh-oh, byeolbit");
        assert_eq!(romanize_korean(vec![LyricLine { time: Duration::from_secs(5), text: "네".into() }])[0].time, Duration::from_secs(5));
    }

    #[test]
    fn detects_japanese_script() {
        assert!(has_japanese("夜空に星が光る ねえ"));
        assert!(has_japanese("【Ado】愛して愛して愛して"));
        assert!(has_japanese("Ah-ah 私のコートには")); // mixed, mostly Japanese
        assert!(!has_japanese("yozora ni hikaru hoshi o miageta"));
        assert!(!has_japanese("Never gonna give you up"));
        assert!(!has_japanese("♪ 123"));
    }

    #[test]
    fn matches_romaji_uploads_by_their_letters() {
        // Run-together romaji vs a person's spaced romaji, for the
        // same (made-up) lines.
        let ours = romaji_grams("yozora nihikaruhoshiwo miageta\nkimi nokoe gamada kikoeru");
        let theirs = romaji_grams("[00:01.00] yozora ni hikaru hoshi o miageta\n[00:04.00] kimi no koe ga mada kikoeru");
        let english = romaji_grams("[00:01.00] I looked up at the stars in the night sky\n[00:04.00] I can still hear your voice");
        let other_song = romaji_grams("[00:01.00] ame no naka de odoru kage\n[00:04.00] tooku made hashiru michi");
        assert!(shared_share(&ours, &theirs) >= 0.6);
        assert!(shared_share(&ours, &english) < 0.3);
        assert!(shared_share(&ours, &other_song) < 0.3);
    }

    #[test]
    fn spots_translated_uploads() {
        let pure = "[00:01.00]夜空に星が光る\n[00:05.00]Oh yeah\n[00:09.00]君の声がまだ聞こえる";
        let translated = "[00:01.00]夜空に星が光る\n[00:01.00]Stars shine in the night sky\n\
                          [00:05.00]君の声がまだ聞こえる\n[00:05.00]I can still hear your voice";
        assert!(japanese_line_share(pure) >= 0.6);
        assert!(japanese_line_share(translated) < 0.6);
        assert_eq!(japanese_line_share(""), 0.0);
    }

    #[test]
    fn lines_up_readings_with_kanji() {
        let r = |text: &str, reading: Option<&str>| Ruby { text: text.into(), reading: reading.map(Into::into) };
        assert_eq!(align("夜空", "よぞら"), vec![r("夜空", Some("よぞら"))]);
        assert_eq!(align("光る", "ひかる"), vec![r("光", Some("ひか")), r("る", None)]);
        assert_eq!(align("取り出す", "とりだす"), vec![r("取", Some("と")), r("り", None), r("出", Some("だ")), r("す", None)]);
        assert_eq!(align("手が", "てが"), vec![r("手", Some("て")), r("が", None)]);
        // A partial reading can't be lined up: no furigana, text intact.
        assert_eq!(align("揃った", "た"), vec![r("揃った", None)]);
        assert_eq!(merge_plain(vec![r("a", None), r("b", None), r("空", Some("そら")), r("c", None)]),
                   vec![r("ab", None), r("空", Some("そら")), r("c", None)]);
    }

    #[test]
    fn recognises_romaji_lyrics() {
        let lines = |text: &str| -> Vec<LyricLine> {
            text.lines().map(|t| LyricLine { time: Duration::ZERO, text: t.into() }).collect()
        };
        // Made-up lines in romaji (with a long vowel, ん, っ and "tch").
        let romaji = lines("yozora ni hikaru hoshi o miageta\nkimi no koe ga mada kikoeru\n\
                            tōi michi wo hashitte kita\nzutto matchi o sagashiteru\nshinpai shinaide ne");
        let english = lines("I looked up at the stars in the night sky\nI can still hear your voice tonight\n\
                             we walked along the river for hours\nnothing ever stays the same forever");
        assert!(lines_look_like_romaji(&romaji));
        assert!(!lines_look_like_romaji(&english));
        assert!(is_romaji_word("shinpai") && is_romaji_word("hashitte") && is_romaji_word("tōi"));
        assert!(!is_romaji_word("forever") && !is_romaji_word("strength"));
    }

    #[test]
    fn slips_of_the_dictionary_are_mended() {
        let words = |list: &[(&str, &str, &str, &str)]| -> Vec<Word> {
            list.iter().map(|(s, r, a, b)| Word { surface: s.to_string(), reading: (!r.is_empty()).then(|| r.to_string()), pos: (a.to_string(), b.to_string()) }).collect()
        };
        let kana = |list| mecab_kana(&mend(words(list)));
        // Taken apart by MeCab, read as one.
        assert_eq!(kana(&[("伽藍", "がらん", "名詞", "一般"), ("洞", "ほら", "名詞", "一般"), ("は", "は", "助詞", "係助詞")]), "がらんどう わ");
        // After a verb 場 is ば, after a noun じょう.
        assert_eq!(kana(&[("踏み", "ふみ", "動詞", "自立"), ("場", "じょう", "名詞", "接尾")]), "ふみば");
        assert_eq!(kana(&[("競技", "きょうぎ", "名詞", "一般"), ("場", "じょう", "名詞", "接尾")]), "きょうぎじょう");
        assert_eq!(kana(&[("揺れる", "ゆれる", "動詞", "自立"), ("都", "と", "名詞", "接尾")]), "ゆれる みやこ");
        assert_eq!(kana(&[("金", "きん", "名詞", "一般"), ("と", "と", "助詞", "並立助詞"), ("銀", "ぎん", "名詞", "一般")]), "きん と ぎん");
        assert_eq!(kana(&[("金", "きん", "名詞", "一般"), ("も", "も", "助詞", "係助詞")]), "かね も");
        // Small kana go to the word they belong to; って stays whole.
        assert_eq!(kana(&[("すっげ", "", "名詞", "一般"), ("ぇすっげ", "", "名詞", "一般")]), "すっげぇ すっげ");
        assert_eq!(kana(&[("たい", "たい", "助動詞", ""), ("って", "って", "助詞", "格助詞")]), "たい って");
        // The same shout again and again.
        assert_eq!(kana(&[("すっげ", "", "名詞", "一般"), ("ぇすっげぇすっげぇよ", "", "名詞", "一般")]), "すっげぇ すっげぇ すっげぇ よ");
    }

    /// Invented phrases, split the way MeCab splits them.
    #[test]
    fn the_words_for_is_stand_alone() {
        let verb = ("動詞", "自立");
        let noun = ("名詞", "一般");
        let aux = ("助動詞", "");
        for (list, want) in [
            (vec![("元気", "げんき", noun), ("です", "", aux)], "げんき です"),
            (vec![("元気", "げんき", noun), ("な", "", aux), ("子", "こ", noun)], "げんき な こ"),
            (vec![("元気", "げんき", noun), ("なら", "", aux)], "げんき なら"),
            (vec![("元気", "げんき", noun), ("だっ", "", aux), ("た", "", aux)], "げんき だった"),
            (vec![("元気", "げんき", noun), ("な", "", aux), ("ん", "", ("名詞", "非自立")), ("だ", "", aux)], "げんき なん だ"),
            (vec![("雨", "あめ", noun), ("でしょ", "", aux), ("う", "", aux)], "あめ でしょう"),
            (vec![("雨", "あめ", noun), ("じゃ", "", ("助詞", "接続助詞")), ("困る", "こまる", verb)], "あめ じゃ こまる"),
            // だ as the past of a verb belongs to it.
            (vec![("飲ん", "のん", verb), ("だ", "", aux)], "のんだ"),
            (vec![("泳い", "およい", verb), ("だ", "", aux)], "およいだ"),
            (vec![("飲ん", "のん", verb), ("じゃ", "", ("助詞", "接続助詞"))], "のんじゃ"),
            (vec![("行く", "いく", verb), ("だろ", "", aux), ("う", "", aux)], "いく だろう"),
            (vec![("ご", "", ("接頭詞", "名詞接続")), ("飯", "はん", noun)], "ごはん"),
            (vec![("や", "", noun), ("だ", "", aux)], "やだ"),
            (vec![("弾け", "はじけ", verb), ("飛ん", "とん", verb), ("だ", "", aux)], "はじけ とんだ"),
            (vec![("雨", "あめ", noun), ("で", "", aux), ("ある", "", aux)], "あめ で ある"),
            (vec![("雨", "あめ", noun), ("じゃ", "", ("助詞", "副助詞")), ("ない", "", aux)], "あめ じゃない"),
            (vec![("見", "み", verb), ("て", "", ("助詞", "接続助詞")), ("ない", "", aux)], "みてない"),
        ] {
            let words: Vec<Word> = list.iter().map(|(s, r, (a, b))| Word { surface: s.to_string(), reading: (!r.is_empty()).then(|| r.to_string()), pos: (a.to_string(), b.to_string()) }).collect();
            assert_eq!(mecab_kana(&mend(words)), want);
        }
    }

    #[test]
    fn katakana_in_the_place_of_hiragana_is_read_as_such() {
        assert_eq!(usual_kana("山ニ登リ海ヲ見ル"), "山に登り海を見る");
        assert_eq!(usual_kana("手ノ平ヲ見タ"), "手の平を見た");
        for as_it_is in ["安全チェック", "赤いドア", "夜ノ街を", "ドイツ車"] {
            assert_eq!(usual_kana(as_it_is), as_it_is);
        }
    }

    #[test]
    fn marks_sit_on_their_words() {
        for (line, want) in [
            ("stop ( ha, ha )", "stop (ha, ha)"),
            ("iku yo（ nē ）~", "iku yo (nē)~"),
            ("( hey ) , koko", "(hey), koko"),
            ("aa . amanojaku !", "aa. amanojaku!"),
            ("“ omae ” wa", "“omae” wa"),
            ("nothing here", "nothing here"),
        ] {
            assert_eq!(tidy_spacing(line), want);
        }
    }

    #[test]
    fn marks_follow_their_word_without_a_space() {
        assert_eq!(tidy_romaji("hana  wa saku"), "hana wa saku");
        assert_eq!(tidy_romaji("nee , nee !"), "nee, nee!");
    }

    /// Lines of "word, kind, sort, reading", with `EOS` after each part.
    fn parse_mecab(rows: &str) -> Vec<Vec<Word>> {
        let part = |rows: &str| rows.lines().map(|row| {
            let f: Vec<&str> = row.split('\t').collect();
            Word::new(f[0], &format!("{},{},*,*,*,*,*,{}", f[1], f[2], f[3]), !f[3].is_empty())
        }).collect();
        rows.split_terminator("EOS\n").map(part).collect()
    }

    #[test]
    fn mecab_words_become_furigana_and_spaced_kana() {
        // What the dictionary has for two parts: "夜空を眺めて" and "天の川".
        let out = "夜空\t名詞\t一般\tヨゾラ\nを\t助詞\t格助詞\tヲ\n眺め\t動詞\t自立\tナガメ\n\
                   て\t助詞\t接続助詞\tテ\nEOS\n天の川\t名詞\t固有名詞\tアマノガワ\nEOS\n";
        let lines = parse_mecab(out);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1][0].reading.as_deref(), Some("あまのがわ"));
        // The reading splits over the kanji around the kana in the word.
        assert_eq!(align("随に", "まにまに"), vec![Ruby { text: "随".into(), reading: Some("まにま".into()) }, Ruby { text: "に".into(), reading: None }]);
        assert_eq!(
            align("天の川", "あまのがわ"),
            vec![
                Ruby { text: "天".into(), reading: Some("あま".into()) },
                Ruby { text: "の".into(), reading: None },
                Ruby { text: "川".into(), reading: Some("がわ".into()) },
            ]
        );
        // Kana for romaji: verb ending kept on the verb, particle apart, and
        // を written as お (sung "o").
        assert_eq!(mecab_kana(&lines[0]), "よぞら お ながめて");
        // Unknown words (no reading) are kept as they are.
        let unknown = parse_mecab("Love\t名詞\t固有名詞\t\nEOS\n");
        assert_eq!(unknown[0][0].reading, None);
        assert_eq!(mecab_kana(&unknown[0]), "Love");
        // Particles sung differently from their spelling: は → わ, へ → え;
        // greetings and auxiliary verbs stay attached.
        let out = "学校\t名詞\t一般\tガッコウ\nへ\t助詞\t格助詞\tヘ\n思う\t動詞\t自立\tオモウ\nEOS\n\
                   愛し\t動詞\t自立\tアイシ\nてる\t動詞\t非自立\tテル\nEOS\n\
                   こんにちは\t感動詞\t一般\tコンニチハ\nEOS\n\
                   これ\t名詞\t代名詞\tコレ\nは\t助詞\t係助詞\tハ\nEOS\n";
        let lines = parse_mecab(out);
        assert_eq!(mecab_kana(&lines[0]), "がっこう え おもう");
        assert_eq!(mecab_kana(&lines[1]), "あいしてる");
        assert_eq!(mecab_kana(&lines[2]), "こんにちわ");
        assert_eq!(mecab_kana(&lines[3]), "これ わ");
    }

    #[test]
    fn switching_script_keeps_the_timing() {
        let at = |s: u64, t: &str| LyricLine { time: Duration::from_secs(s), text: t.into() };
        // The song's own (Japanese) lines, and our romaji of them.
        let primary = vec![at(10, "夜空"), at(14, "星"), at(18, "君の声"), at(30, "夜空"), at(34, "星")];
        let ours = vec![
            at(10, "yozora ni hikaru"), at(14, "hoshi wo miageta"), at(18, "kiminokoe ga kikoeru"),
            at(30, "yozora ni hikaru"), at(34, "hoshi wo miageta"),
        ];
        // An upload timed differently, with an extra line and one missing.
        let theirs = vec![
            at(12, "Yozora ni hikaru"), at(16, "Hoshi o miageta"), at(19, "(la la la)"),
            at(21, "Kimi no koe ga kikoeru"), at(33, "Yozora ni hikaru"),
        ];
        let romaji: Vec<String> = theirs.iter().map(|l| l.text.clone()).collect();
        let out = retime(&primary, &ours, &theirs, &romaji);
        let times: Vec<u64> = out.iter().map(|l| l.time.as_secs()).collect();
        assert_eq!(times, [10, 14, 18, 30, 34], "timing is the song's own");
        let words: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(words, [
            "Yozora ni hikaru", "Hoshi o miageta", "Kimi no koe ga kikoeru",
            "Yozora ni hikaru", "hoshi wo miageta", // no counterpart: our line
        ]);
    }

    #[test]
    fn name_only_search_rejects_other_songs_of_the_same_name() {
        let rec = |name: &str, artist: &str, duration: f64, synced: &str| Record {
            track_name: Some(name.into()),
            artist_name: Some(artist.into()),
            duration: Some(duration),
            synced_lyrics: Some(synced.into()),
            plain_lyrics: Some("words".into()),
            ..Record::default()
        };
        let candidates = vec![
            rec("Some Name", "English Band", 193.0, "[00:01.00]paper boats on the river"), // same length, wrong song
            rec("Other Name", "Someone", 194.0, "[00:01.00]夜空に星が光る"),              // wrong name
            rec("Some Name", "Original", 194.0, "[00:01.00]夜空に星が光る"),              // the one
            rec("Some Name", "Original", 230.0, "[00:01.00]夜空に星が光る"),              // other cut
        ];
        let picked = pick_by_name(candidates.clone(), 193.2, "Some Name", true).unwrap();
        assert_eq!(picked.duration, Some(194.0));
        assert!(picked.synced_lyrics.unwrap().contains('夜'));
        // Romaji counts as Japanese; English of the same length still doesn't.
        let romaji = rec("Some Name", "Original", 193.5,
            "[00:01.00]yozora ni hikaru hoshi o miageta\n[00:04.00]kimi no koe ga mada kikoeru\n\
             [00:07.00]tooi michi wo hashitte kita\n[00:10.00]shinpai shinaide matteru yo");
        let with_romaji = vec![candidates[0].clone(), romaji];
        assert_eq!(pick_by_name(with_romaji, 193.2, "Some Name", true).unwrap().duration, Some(193.5));
        // For a non-Japanese track the language isn't constrained.
        assert_eq!(pick_by_name(candidates.clone(), 193.2, "Some Name", false).unwrap().duration, Some(193.0));
        // Nothing within the length tolerance: nothing at all.
        assert!(pick_by_name(candidates, 150.0, "Some Name", true).is_none());
    }

    #[test]
    fn drops_synced_lines_timed_past_the_end() {
        let rec = || Record {
            synced_lyrics: Some("[00:10.00]a\n[03:58.59]b".into()),
            plain_lyrics: Some("a\nb".into()),
            ..Record::default()
        };
        // Lines run to 3:58 but the file is 200 s long: keep the words only.
        let r = check_timing(rec(), 200.0);
        assert!(r.synced_lyrics.is_none() && r.plain_lyrics.is_some());
        assert!(check_timing(rec(), 256.0).synced_lyrics.is_some());
        assert!(check_timing(rec(), 0.0).synced_lyrics.is_some());
    }

    #[test]
    fn the_songs_own_language_wins_over_translations() {
        let up = |lrc: &str, duration: f64| Record { synced_lyrics: Some(lrc.into()), plain_lyrics: Some("words".into()), ..rec("Song", duration, true) };
        let korean = "[00:01.00]창밖에 비가 내려요\n[00:05.00]내 손을 잡아 줘요\n[00:09.00]Stay with me";
        let english = "[00:01.00]The rain is falling outside of the window\n[00:05.00]Please take my hand and hold it\n[00:09.00]Stay with me tonight and tomorrow";
        // The tags say Korean: a translation doesn't win by being closer in length.
        let got = pick(vec![up(english, 200.0), up(english, 200.2), up(korean, 201.0)], 200.0, "Song", Some("ko")).unwrap();
        assert_eq!(got.duration, Some(201.0));
        // The tags say nothing, but a third of the uploads are Korean.
        let got = pick(vec![up(english, 200.0), up(english, 200.2), up(korean, 201.0)], 200.0, "Song", None).unwrap();
        assert_eq!(got.duration, Some(201.0));
        // One translated upload doesn't turn an English song Korean.
        let got = pick(vec![up(english, 200.0), up(english, 200.2), up(english, 200.3), up(korean, 200.0)], 200.0, "Song", None).unwrap();
        assert_eq!(got.lang(), Some("en"));
    }

    #[test]
    fn a_shift_is_only_used_when_it_is_certain() {
        // An uneven rhythm, as in a song.
        let times: Vec<f64> = (0..40).map(|i| 10.0 + i as f64 * 4.0 + ((i * i * 7) % 13) as f64 * 0.21).collect();
        let lines: Vec<LyricLine> = times.iter().map(|t| LyricLine { time: Duration::from_secs_f64(*t), text: "words".into() }).collect();
        // The video starts 2.9 s later; people subtitle a little unevenly,
        // and add a line or two.
        let mut sung: Vec<f64> = times.iter().enumerate().map(|(i, t)| t + 2.9 + [0.05, -0.1, 0.12][i % 3]).collect();
        sung.push(3.0);
        let shift = common_shift(&lines, &sung).unwrap();
        assert!((shift - 2.9).abs() < 0.1, "{shift}");
        // Another arrangement: no shift fits, so none is made up.
        let other: Vec<f64> = (0..40).map(|i| 12.0 + i as f64 * 5.3 + ((i * 5) % 7) as f64 * 0.4).collect();
        assert_eq!(common_shift(&lines, &other), None);
        assert_eq!(common_shift(&lines[..5], &sung), None, "too little to go by");
    }

    #[test]
    fn subtitles_become_lyrics() {
        let json = r#"{"events":[{"tStartMs":0,"dDurationMs":900000},
            {"tStartMs":1000,"dDurationMs":2000,"segs":[{"utf8":"♪ first"},{"utf8":" line\n"}]},
            {"tStartMs":3500,"dDurationMs":1500,"segs":[{"utf8":"two\nrows"}]},
            {"tStartMs":20000,"dDurationMs":1000,"segs":[{"utf8":"after the solo"}]}]}"#;
        let lines = parse_captions(json).unwrap();
        let got: Vec<(u64, &str)> = lines.iter().map(|l| (l.time.as_millis() as u64, l.text.as_str())).collect();
        assert_eq!(got, [(1000, "first line"), (3500, "two rows"), (5000, ""), (20000, "after the solo")]);
        // They are saved like any other lyrics.
        assert_eq!(parse_lrc(&to_lrc(&lines)).unwrap(), lines);
        assert_eq!(parse_captions(r#"{"events":[]}"#), None);
    }

    #[test]
    fn unreadable_words_get_no_reading() {
        let words = parse_mecab("磊々\t名詞\t一般\t々\nEOS\n空\t名詞\t一般\tソラ\nEOS\n");
        assert_eq!((words[0][0].reading.as_deref(), words[1][0].reading.as_deref()), (None, Some("そら")));
    }

    fn rec(name: &str, duration: f64, synced: bool) -> Record {
        Record {
            track_name: Some(name.into()),
            artist_name: None,
            duration: Some(duration),
            instrumental: Some(false),
            plain_lyrics: Some("words".into()),
            synced_lyrics: synced.then(|| "[00:01.00]words".into()),
            ..Record::default()
        }
    }

    #[test]
    fn clean_uploads_win_over_ones_with_a_translation_woven_in() {
        // Every sung line followed by its translation at the same time.
        let woven = "[00:01.00]夜空に星\n[00:01.00]Stars in the night sky\n\
                     [00:05.00]君の声\n[00:05.00]Your voice\n[00:09.00]遠い道\n[00:09.00]A long road";
        let clean = "[00:01.20]夜空に星\n[00:05.10]君の声\n[00:09.30]遠い道";
        let with = |lrc: &str, duration: f64| Record { synced_lyrics: Some(lrc.into()), ..rec("Song", duration, true) };
        assert!(with(woven, 200.0).interleaved());
        assert!(!with(clean, 200.0).interleaved());
        // The woven one is closer in length, the clean one still wins.
        let got = pick(vec![with(woven, 200.0), with(clean, 201.5)], 200.0, "Song", None).unwrap();
        assert_eq!(got.duration, Some(201.5));
        // With nothing clean, the woven one is still better than nothing.
        assert!(pick(vec![with(woven, 200.0)], 200.0, "Song", None).is_some());
    }

    #[test]
    fn lyrics_to_choose_from() {
        let timed = |artist: &str, secs: f64, words: &str| Record { track_name: Some("Song".into()), artist_name: Some(artist.into()), duration: Some(secs), synced_lyrics: Some(format!("[00:01.00] \n[00:02.00] {words}\n[00:05.00] two\n[00:09.00] three")), ..Record::default() };
        let words = Record { artist_name: Some("words".into()), plain_lyrics: Some("one\ntwo\nthree".into()), ..Record::default() };
        let list = vec![words, timed("longer", 240.0, "eins"), timed("fits", 200.5, "one"), timed("again", 201.0, "one"), timed("own", 199.0, "ひとつの歌"), Record { instrumental: Some(true), ..Record::default() }];
        let offers = sorted_offers(list, 200.0, Some("ja"));
        assert_eq!(offers.iter().map(|o| o.artist.as_str()).collect::<Vec<_>>(), ["own", "fits", "longer", "words"]);
        assert_eq!((offers[1].start.as_slice(), offers[1].fits(200.0), offers[2].fits(200.0), offers[3].synced), (["one".to_string(), "two".into()].as_slice(), true, false, false));
    }

    #[test]
    fn pasted_text_with_or_without_times() {
        let lines = |text: &str| from_pasted(text).map(|r| (r.is_synced(), r.into_lyrics().lines().unwrap().len()));
        assert_eq!(lines("[00:02.00] pasted\n[00:05.00] two"), Some((true, 2)));
        assert_eq!(lines("only words\n\ntwo\nthree"), Some((false, 4)));
        assert_eq!(lines("https://example.com/watch"), None);
        assert_eq!(lines(""), None);
    }

    #[test]
    fn what_was_asked_for_before_other_lyrics_were_chosen_is_dropped() {
        let q = Query { path: "song.mp3".into(), title: "Song".into(), artist: "Someone".into(), duration: Duration::from_secs(200), yt_id: None };
        let sheet = |text: &str| Arc::new(Sheet::new(from_pasted(text).unwrap().into_lyrics(), &q));
        let first = |b: &Book| b.sheet(&q.path).map(|s| s.lyrics.lines().unwrap()[0].text.clone());
        let mut book = Book::default();
        assert_eq!(book.needed(&q).len(), 1);
        let old = Done::Sheet(book.turn, q.path.clone(), sheet("old\ntwo\nthree"));
        book.forget(&q.path);
        assert_eq!(book.needed(&q).len(), 1);
        book.finish(old);
        assert_eq!(first(&book), None);
        book.finish(Done::Sheet(book.turn, q.path.clone(), sheet("new\ntwo\nthree")));
        assert_eq!(first(&book).as_deref(), Some("new"));
    }

    #[test]
    fn picks_synced_only_when_duration_matches() {
        // Closest synced cut within tolerance wins.
        let got = pick(vec![rec("Lemon", 274.0, true), rec("Lemon", 256.0, true), rec("Lemon", 255.0, true)], 255.4, "Lemon", None).unwrap();
        assert_eq!(got.duration, Some(255.0));
        assert!(got.synced_lyrics.is_some());

        // Only a different cut is synced: show its words unsynced.
        let got = pick(vec![rec("Lemon", 274.0, true)], 255.0, "Lemon", None).unwrap();
        assert!(got.synced_lyrics.is_none() && got.plain_lyrics.is_some());

        // Unrelated song with a matching name is not used for plain fallback.
        assert!(pick(vec![rec("Something Else", 300.0, false)], 255.0, "Lemon", None).is_none());
    }

    #[test]
    fn records_convert_and_round_trip_through_the_cache_format() {
        let r: Record = serde_json::from_str(
            r#"{"id":1,"trackName":"T","artistName":"A","duration":214.0,"instrumental":false,
                "plainLyrics":"a\nb","syncedLyrics":"[00:01.00]a\n[00:02.00]b"}"#,
        )
        .unwrap();
        let cached: Record = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(matches!(cached.into_lyrics(), Lyrics::Synced(l) if l.len() == 2));

        let instrumental: Record =
            serde_json::from_str(r#"{"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#).unwrap();
        assert_eq!(instrumental.into_lyrics(), Lyrics::Instrumental);
    }
}

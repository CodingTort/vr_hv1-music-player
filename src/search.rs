//! Finds songs the way people type: words in any order, with a typo, without
//! accents and apostrophes, in romaji or pinyin for names in other scripts,
//! or by a line of the lyrics.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::lang;
use crate::queue::SongRef;

/// Where to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    All,
    Title,
    Artist,
    Album,
    Genre,
}

/// Text as it is compared: small letters, no accents, katakana as hiragana,
/// words with single spaces between them.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfkc().flat_map(char::to_lowercase) {
        match c {
            'ァ'..='ヶ' => out.extend(char::from_u32(c as u32 - 0x60)),
            'ぁ'..='ゖ' | 'ー' => out.push(c),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ø' => out.push('o'),
            'đ' | 'ð' => out.push('d'),
            'ł' => out.push('l'),
            'ı' => out.push('i'),
            // "Don't" is found as "dont".
            '\'' | '’' | '‘' | '`' | '´' | 'ʼ' => {}
            c if is_combining_mark(c) => {}
            c if c.is_alphanumeric() => out.extend(std::iter::once(c).nfd().filter(|c| !is_combining_mark(*c))),
            _ if out.is_empty() || out.ends_with(' ') => {}
            _ => out.push(' '),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Romaji in one spelling: "Tōkyō", "Toukyou" and "Tokyo", or "shi" and "si"
/// are the same. Only letters, without spaces.
fn squash(text: &str) -> String {
    let mut s: String = fold(text).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    for (from, to) in [("ou", "o"), ("oo", "o"), ("uu", "u"), ("aa", "a"), ("ii", "i"), ("ee", "e"), ("ei", "e"), ("tch", "tt"), ("sh", "s"), ("ch", "t"), ("ts", "t"), ("dz", "z"), ("j", "z"), ("f", "h"), ("l", "r"), ("mb", "nb"), ("mp", "np"), ("wo", "o")] {
        s = s.replace(from, to);
    }
    // "kyo" as "kio", "sya" as "sa".
    let letters: Vec<char> = s.chars().collect();
    let vowel = |c: Option<&char>| c.is_some_and(|c| "aiueo".contains(*c));
    letters.iter().enumerate().filter(|(i, c)| !(**c == 'y' && *i > 0 && !vowel(letters.get(i - 1)) && vowel(letters.get(i + 1)))).map(|(_, c)| c).collect()
}

/// How well a word fits that was probably typed wrong.
const TYPO: u32 = 2;

/// A name, ready to be compared.
#[derive(Debug, Clone, Default)]
struct Name {
    plain: String,
    /// How it is spelled in Latin letters, if it isn't: as one, and by words.
    spelled: Vec<String>,
    words: Vec<String>,
}

/// What was typed, in the same form.
struct Asked {
    whole: String,
    /// Without the spaces.
    joined: String,
    words: Vec<(String, String)>,
    squashed: String,
}

impl Asked {
    fn new(text: &str) -> Asked {
        let whole = fold(text);
        let words = whole.split(' ').filter(|w| !w.is_empty()).map(|w| (w.to_string(), squash(w))).collect();
        Asked { joined: whole.replace(' ', ""), squashed: if whole.is_ascii() { squash(&whole) } else { String::new() }, whole, words }
    }
}

impl Name {
    fn new(text: &str, spelled: &[String]) -> Name {
        let squashed = |parts: &mut dyn Iterator<Item = &str>| parts.map(squash).filter(|s| !s.is_empty()).collect();
        Name { plain: fold(text), spelled: squashed(&mut spelled.iter().map(String::as_str)), words: squashed(&mut spelled.iter().flat_map(|s| s.split(' '))) }
    }

    /// How well one word fits: 0 not at all, 10 exactly.
    fn fits(&self, word: &str, squashed: &str) -> u32 {
        let mut best = 0;
        for w in self.plain.split(' ') {
            let fit = match () {
                _ if w == word => return 10,
                _ if w.starts_with(word) => 8,
                _ if w.contains(word) => 5,
                _ if is_typo(word, w) => TYPO,
                _ => 0,
            };
            best = best.max(fit);
        }
        if best < 6 && squashed.len() >= 2 && word.is_ascii() {
            for s in &self.spelled {
                let fit = match () {
                    _ if s.starts_with(squashed) => 6,
                    _ if squashed.len() >= 3 && s.contains(squashed) => 4,
                    _ if is_typo(squashed, s) => TYPO,
                    // (Senbon-zakura, though 桜 alone is sakura.)
                    _ if self.words.iter().any(|w| is_typo(squashed, w)) => TYPO,
                    _ => 0,
                };
                best = best.max(fit);
            }
        }
        best
    }

    /// The same for all that was typed as one: "lovemeforever", "千本 桜".
    fn fits_whole(&self, asked: &Asked) -> u32 {
        let joined = self.plain.replace(' ', "");
        match () {
            _ if joined == asked.joined => 50,
            _ if joined.starts_with(&asked.joined) => 25,
            _ if asked.joined.chars().count() >= 2 && joined.contains(&asked.joined) => 9,
            _ if asked.squashed.len() >= 3 && self.spelled.contains(&asked.squashed) => 40,
            _ if asked.squashed.len() >= 3 && self.spelled.iter().any(|s| s.starts_with(&asked.squashed)) => 20,
            _ if asked.squashed.len() >= 4 && self.spelled.iter().any(|s| s.contains(&asked.squashed)) => 7,
            _ if self.spelled.iter().any(|s| is_typo(&asked.squashed, s)) => TYPO,
            _ => 0,
        }
    }
}

/// Whether `word` was probably meant to be `real`, or its beginning.
fn is_typo(word: &str, real: &str) -> bool {
    // Short words, and those of characters, are too easily something else.
    if !word.is_ascii() || word.len() < 4 || word.chars().zip(real.chars()).take(2).all(|(a, b)| a != b) {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (word.chars().collect(), real.chars().collect());
    let allowed = if a.len() > 5 && a.first() == b.first() { 2 } else { 1 };
    let ends = a.len() - allowed..=(a.len() + allowed).min(b.len());
    !ends.is_empty() && distances(&a, &b[..*ends.end()])[*ends.start()..].iter().any(|d| *d <= allowed)
}

/// Letters added, left out, swapped or replaced between `a` and each
/// beginning of `b`.
fn distances(a: &[char], b: &[char]) -> Vec<usize> {
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let other = (a[i - 1] != b[j - 1]) as usize;
            let mut least = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + other);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(before[j - 2] + 1);
            }
            row[j] = least;
        }
        before = std::mem::replace(&mut last, row);
    }
    last
}

/// A line of lyrics: how it is compared, and how it is shown.
#[derive(Debug, Clone)]
struct Line {
    plain: String,
    spelled: String,
    shown: String,
}

/// The library's names and lyrics, made ready in the background.
#[derive(Debug, Default)]
pub struct Index {
    names: HashMap<String, Name>,
    lyrics: HashMap<PathBuf, Vec<Line>>,
}

/// What was found, best first.
#[derive(Default)]
pub struct Found {
    pub songs: Vec<SongRef>,
    /// Songs in whose lyrics it is, with the line.
    pub lines: Vec<(SongRef, String)>,
}

impl Index {
    pub async fn build(songs: Vec<SongRef>) -> Index {
        let texts: HashSet<&String> = songs.iter().flat_map(|s| [&s.title, &s.artist, &s.album, &s.genre]).filter(|t| !t.is_empty()).collect();
        let texts: Vec<String> = texts.into_iter().cloned().collect();
        let spelled = crate::lyrics::spell(&texts).await;
        let names = texts.into_iter().zip(&spelled).map(|(t, s)| (t.clone(), Name::new(&t, s))).collect();

        let mut lyrics: HashMap<PathBuf, Vec<Line>> = HashMap::new();
        for song in &songs {
            let lines = crate::lyrics::known_lines(song.path());
            if !lines.is_empty() {
                lyrics.insert(song.path().to_path_buf(), lines.into_iter().map(|shown| Line { plain: fold(&shown), spelled: String::new(), shown }).collect());
            }
        }
        // Romaji for all of it: a moment's work, unless the library is huge.
        const MANY: usize = 30_000;
        let other: Vec<&mut Line> = lyrics.values_mut().flatten().filter(|l| l.shown.chars().any(|c| lang::is_kana(c) || lang::is_han(c) || lang::is_hangul(c))).collect();
        if other.len() < MANY {
            let shown: Vec<String> = other.iter().map(|l| l.shown.clone()).collect();
            for (line, spelled) in other.into_iter().zip(crate::lyrics::spell(&shown).await) {
                line.spelled = spelled.iter().map(|s| squash(s)).collect::<Vec<_>>().join(" ");
            }
        }
        Index { names, lyrics }
    }

    fn name(&self, text: &str) -> Cow<'_, Name> {
        self.names.get(text).map_or_else(|| Cow::Owned(Name::new(text, &[])), Cow::Borrowed)
    }

    /// Songs for what was typed; equally good ones by how often they were
    /// `played`.
    pub fn find(&self, songs: &[SongRef], text: &str, field: Field, played: impl Fn(&Path) -> u32) -> Found {
        let asked = Asked::new(text);
        if asked.joined.is_empty() {
            return Found::default();
        }
        let mut hits: Vec<(bool, u32, u32, &SongRef)> = Vec::new();
        // How well each name fits, as a whole and each of the words: many
        // songs have the same artist, album or genre.
        let mut fits: Vec<(u32, Vec<u32>)> = Vec::new();
        let mut known: HashMap<&str, usize> = HashMap::new();
        for song in songs {
            // As shown, and as in the file.
            let names = [(Field::Title, &song.title, 10), (Field::Artist, &song.artist, 8), (Field::Album, &song.album, 5), (Field::Genre, &song.genre, 3), (Field::Title, &song.track.title, 4), (Field::Artist, &song.track.artist, 3)];
            let names = names.map(|(f, name, weight)| {
                let counts = (field == Field::All || field == f) && !name.is_empty();
                counts.then(|| {
                    let at = *known.entry(name).or_insert_with(|| {
                        let n = self.name(name);
                        fits.push((n.fits_whole(&asked), asked.words.iter().map(|(w, s)| n.fits(w, s)).collect()));
                        fits.len() - 1
                    });
                    (at, weight)
                })
            });
            let best = |fit: &dyn Fn(&(u32, Vec<u32>)) -> u32| names.iter().flatten().map(|(at, weight)| fit(&fits[*at]) * weight).max().unwrap_or(0);
            let whole = best(&|f| f.0);
            // Each word has to be somewhere.
            let words = (0..asked.words.len()).map(|w| best(&|f| f.1[w])).try_fold(0, |sum, fit| (fit > 0).then_some(sum + fit));
            let score = whole + words.map_or(0, |sum| sum / asked.words.len() as u32);
            if score > 0 {
                let names = || names.iter().flatten().map(|(at, _)| &fits[*at]);
                let sure = names().any(|f| f.0 > TYPO) || (0..asked.words.len()).all(|w| names().any(|f| f.1[w] > TYPO));
                hits.push((sure, score, played(song.path()), song));
            }
        }
        // What may be meant is only of use when nothing fits as it is typed.
        if hits.iter().any(|h| h.0) {
            hits.retain(|h| h.0);
        }
        hits.sort_by_key(|(_, score, plays, _)| std::cmp::Reverse((*score, *plays)));
        let songs_found = hits.into_iter().map(|(.., s)| s.clone()).collect();
        let lines = if field == Field::All { self.in_lyrics(songs, &asked) } else { Vec::new() };
        Found { songs: songs_found, lines }
    }

    fn in_lyrics(&self, songs: &[SongRef], asked: &Asked) -> Vec<(SongRef, String)> {
        let letters = asked.joined.chars().count();
        if letters < if asked.joined.is_ascii() { 6 } else { 3 } {
            return Vec::new();
        }
        let has = |l: &&Line| l.plain.contains(&asked.whole) || !asked.joined.is_ascii() && l.plain.replace(' ', "").contains(&asked.joined) || asked.squashed.len() >= 6 && l.spelled.contains(&asked.squashed);
        songs.iter().filter_map(|s| Some((s.clone(), self.lyrics.get(s.path())?.iter().find(has)?.shown.clone()))).collect()
    }

    /// Tells whether an artist, album, genre or playlist is meant.
    pub fn meant(&self, text: &str) -> impl Fn(&str) -> bool + '_ {
        let asked = Asked::new(text);
        move |name| {
            let name = self.name(name);
            !asked.joined.is_empty() && (name.fits_whole(&asked) >= 20 || asked.words.iter().all(|(w, s)| name.fits(w, s) > TYPO))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::tests::song;

    fn index(names: &[(&str, &[&str])]) -> Index {
        let spelled = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Index { names: names.iter().map(|(n, s)| (n.to_string(), Name::new(n, &spelled(s)))).collect(), lyrics: HashMap::new() }
    }

    #[test]
    fn text_is_compared_without_what_people_leave_out() {
        assert_eq!(fold("Don’t Stop Me Now!"), "dont stop me now");
        assert_eq!(fold("  Beyoncé — Déjà Vu"), "beyonce deja vu");
        assert_eq!(fold("ＡＤＯ　ウッセェワ"), "ado うっせぇわ");
        assert_eq!(fold("Straße (Ørsted)"), "strasse orsted");
        for (a, b) in [("Tōkyō", "toukyou"), ("shinigami", "sinigami"), ("usseewa", "ussee wa"), ("Shimbun", "shinbun"), ("jūsei", "zyuusei")] {
            assert_eq!(squash(a), squash(b), "{a}");
        }
    }

    #[test]
    fn typos_are_forgiven_but_not_other_words() {
        for (typed, real) in [("vampier", "vampire"), ("beleiver", "believer"), ("evrything", "everything"), ("belivr", "believer"), ("nevr", "never")] {
            assert!(is_typo(typed, real), "{typed}");
        }
        for (typed, real) in [("love", "life"), ("ado", "add"), ("songs", "wrong"), ("listen", "lesson"), ("monday", "sunday")] {
            assert!(!is_typo(typed, real), "{typed}");
        }
    }

    #[test]
    fn songs_are_found_however_they_are_typed() {
        let songs = [
            song("/1", "うっせぇわ", "Ado"),
            song("/2", "千本桜", "Ado"),
            song("/3", "Never Gonna Give You Up", "Rick Astley"),
            song("/4", "Don't Stop Me Now", "Queen"),
            song("/5", "Love me forever!", "Ado"),
            song("/6", "Love Story", "Taylor Swift"),
        ];
        let index = index(&[("うっせぇわ", &["ussee wa"]), ("千本桜", &["senbon sakura", "qiān běn yīng"])]);
        let find = |text: &str| index.find(&songs, text, Field::All, |_| 0).songs.iter().map(|s| s.path().to_string_lossy().to_string()).collect::<Vec<_>>();
        for (typed, first) in [
            ("usseewa", "/1"),
            ("ussewa", "/1"),
            ("ウッセェワ", "/1"),
            ("senbon zakura", "/2"),
            ("senbonzakura", "/2"),
            ("sakura", "/2"),
            ("qianben", "/2"),
            ("千本 桜", "/2"),
            ("ado senbonzakura", "/2"),
            ("astley never", "/3"),
            ("nevr gona give", "/3"),
            ("dont stop", "/4"),
            ("lovemeforever", "/5"),
            ("love story", "/6"),
        ] {
            assert_eq!(find(typed).first().map(String::as_str), Some(first), "{typed}");
        }
        assert_eq!(find("ado").len(), 3);
        assert_eq!(find("stop"), ["/4"], "“Story” is only close");
        assert!(find("xyzzy").is_empty() && find(" ! ").is_empty());
        assert_eq!(index.find(&songs, "love", Field::Artist, |_| 0).songs.len(), 0);
        // Of two that fit as well, the one played more.
        let played = index.find(&songs, "love", Field::Title, |p| (p == Path::new("/6")) as u32).songs;
        assert_eq!(played[0].path(), Path::new("/6"));
        assert!(index.meant("ado")("Ado") && index.meant("swift")("Taylor Swift") && !index.meant("ado")("Queen"));
    }

    #[test]
    fn a_line_of_the_lyrics_finds_its_song() {
        let songs = [song("/1", "One", "A"), song("/2", "Two", "B")];
        let line = |shown: &str, spelled: &str| Line { plain: fold(shown), spelled: squash(spelled), shown: shown.into() };
        let mut index = index(&[]);
        index.lyrics.insert("/2".into(), vec![line("La la la", ""), line("空を見上げて", "sora wo miagete")]);
        let find = |text: &str| index.find(&songs, text, Field::All, |_| 0).lines.iter().map(|(s, l)| (s.title.clone(), l.clone())).collect::<Vec<_>>();
        assert_eq!(find("空を見"), [("Two".to_string(), "空を見上げて".to_string())]);
        assert_eq!(find("sora o miagete").len(), 1);
        assert_eq!(find("la la la").len(), 1);
        assert!(find("la").is_empty());
    }
}

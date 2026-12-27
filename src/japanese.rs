//! Japanese read aloud, without other programs: words and their readings from
//! MeCab's dictionary, and kana in Latin letters.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// IPAdic as MeCab compiles it: known words, how to guess unknown ones, what
/// two kinds of words next to each other cost, and the kinds of characters.
pub struct Dictionary {
    known: Words,
    unknown: Words,
    costs: Vec<u8>,
    chars: Vec<u8>,
    /// For each kind of character: where its unknown words are.
    kinds: Vec<Option<u32>>,
}

const FILES: [&str; 4] = ["sys.dic", "unk.dic", "matrix.bin", "char.bin"];

/// The dictionary as it comes with the Python package `ipadic`, an exact
/// version. Free to use (the ICOT and NAIST licences, which come with it).
const SOURCE: &str = "https://files.pythonhosted.org/packages/e7/4e/c459f94d62a0bef89f866857bc51b9105aff236b83928618315b41a26b7b/ipadic-1.0.0.tar.gz";

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A `.dic` file: a trie over the words' bytes, a list of entries, and what
/// is said about each.
struct Words {
    bytes: Vec<u8>,
    entries: usize,
    notes: usize,
}

struct Entry {
    left: u16,
    right: u16,
    cost: i16,
    note: u32,
}

impl Words {
    const HEAD: usize = 72;

    fn open(bytes: Vec<u8>) -> Option<Self> {
        let utf8 = bytes.get(40..Self::HEAD)?.to_ascii_lowercase().starts_with(b"utf");
        let sizes = [24, 28, 32].map(|at| u32_at(&bytes, at) as usize);
        let (entries, notes) = (Self::HEAD + sizes[0], Self::HEAD + sizes[0] + sizes[1]);
        let whole = (u32_at(&bytes, 0) ^ 0xef71_8f77) as usize == bytes.len() && notes + sizes[2] == bytes.len();
        (utf8 && whole).then_some(Self { bytes, entries, notes })
    }

    /// Where a node of the trie leads, if it belongs to `parent`.
    fn node(&self, at: usize, parent: i32) -> Option<i32> {
        let at = Self::HEAD + at * 8;
        (at < self.entries && u32_at(&self.bytes, at + 4) == parent as u32).then(|| u32_at(&self.bytes, at) as i32)
    }

    /// Every word that `text` starts with: which it is, and its length.
    fn at_start_of(&self, text: &[u8]) -> Vec<(u32, usize)> {
        let mut found = Vec::new();
        let mut at = u32_at(&self.bytes, Self::HEAD) as i32;
        for i in 0..=text.len() {
            if let Some(n) = self.node(at as usize, at).filter(|n| *n < 0) {
                found.push(((-n - 1) as u32, i));
            }
            match text.get(i).and_then(|b| self.node(at as usize + *b as usize + 1, at)) {
                Some(next) => at = next,
                None => break,
            }
        }
        found
    }

    fn entries(&self, which: u32) -> impl Iterator<Item = Entry> + '_ {
        (0..which as usize & 0xff).map(move |i| {
            let at = self.entries + ((which as usize >> 8) + i) * 16;
            Entry { left: u16_at(&self.bytes, at), right: u16_at(&self.bytes, at + 2), cost: u16_at(&self.bytes, at + 6) as i16, note: u32_at(&self.bytes, at + 8) }
        })
    }

    fn note(&self, at: u32) -> &str {
        let from = self.bytes.get(self.notes + at as usize..).unwrap_or_default();
        let end = from.iter().position(|b| *b == 0).unwrap_or(0);
        std::str::from_utf8(&from[..end]).unwrap_or("")
    }
}

/// What the dictionary says about a kind of character.
#[derive(Clone, Copy, Default)]
struct Kind(u32);

impl Kind {
    fn number(self) -> usize {
        (self.0 >> 18) as usize & 0xff
    }
    /// Unknown words of up to so many characters are tried.
    fn length(self) -> u32 {
        self.0 >> 26 & 0xf
    }
    /// All of the same kind in a row are tried as one word.
    fn groups(self) -> bool {
        self.0 >> 30 & 1 == 1
    }
    /// Unknown words are tried even where there are known ones.
    fn always(self) -> bool {
        self.0 >> 31 == 1
    }
    fn is_like(self, other: Kind) -> bool {
        self.0 & other.0 & 0x3ffff != 0
    }
}

/// A possible word somewhere in a line.
#[derive(Default)]
struct Node {
    start: usize,
    end: usize,
    left: u16,
    right: u16,
    cost: i64,
    /// `None`: guessed, not in the dictionary.
    note: Option<u32>,
    guess: u32,
    before: usize,
}

impl Dictionary {
    pub fn open(dir: &Path) -> Option<Self> {
        let [known, unknown, costs, chars] = FILES.map(|f| std::fs::read(dir.join(f)).unwrap_or_default());
        let (known, unknown) = (Words::open(known)?, Words::open(unknown)?);
        let (left, right) = (u16_at(&costs, 0) as usize, u16_at(&costs, 2) as usize);
        let count = u32_at(&chars, 0) as usize;
        if left == 0 || costs.len() != 4 + left * right * 2 || chars.len() != 4 + count * 32 + 0xffff * 4 {
            return None;
        }
        let kinds = (0..count)
            .map(|i| {
                let name = chars[4 + i * 32..][..32].split(|b| *b == 0).next().unwrap_or_default();
                unknown.at_start_of(name).into_iter().find(|(_, len)| *len == name.len()).map(|(which, _)| which)
            })
            .collect();
        Some(Self { known, unknown, costs, chars, kinds })
    }

    /// The character at a place: its kind, and its length in bytes.
    fn char_at(&self, text: &str, at: usize) -> (Kind, usize) {
        let c = text[at..].chars().next().unwrap_or('\0');
        let code = if (c as u32) < 0xffff { c as usize } else { 0 };
        (Kind(u32_at(&self.chars, 4 + self.kinds.len() * 32 + code * 4)), c.len_utf8())
    }

    /// Goes on as long as the characters are of the same kind: where that
    /// ends, how many there were, and what comes there.
    fn while_like(&self, text: &str, mut at: usize, mut kind: Kind) -> (usize, usize, Kind, usize) {
        let mut count = 0;
        let mut next = (Kind::default(), 0);
        while at < text.len() {
            next = self.char_at(text, at);
            if !kind.is_like(next.0) {
                break;
            }
            (at, kind) = (at + next.1, next.0);
            count += 1;
        }
        (at, count, next.0, next.1)
    }

    /// All words that could begin at a place, known and guessed.
    fn words_at(&self, text: &str, at: usize) -> Vec<Node> {
        const LONGEST_GROUP: usize = 24;
        let (start, _, kind, first) = self.while_like(text, at, self.char_at(" ", 0).0);
        let mut found = Vec::new();
        if start == text.len() {
            return found;
        }
        for (which, len) in self.known.at_start_of(&text.as_bytes()[start..]) {
            found.extend(self.known.entries(which).map(|e| Node { start, end: start + len, left: e.left, right: e.right, cost: e.cost.into(), note: Some(e.note), ..Node::default() }));
        }
        if !found.is_empty() && !kind.always() {
            return found;
        }
        let guess = |end: usize, found: &mut Vec<Node>| {
            if let Some(Some(which)) = self.kinds.get(kind.number()) {
                found.extend(self.unknown.entries(*which).map(|e| Node { start, end, left: e.left, right: e.right, cost: e.cost.into(), guess: e.note, ..Node::default() }));
            }
        };
        let mut end = start + first;
        let mut group = None;
        if kind.groups() {
            let (to, count, ..) = self.while_like(text, end, kind);
            if count <= LONGEST_GROUP {
                guess(to, &mut found);
            }
            group = Some(to);
        }
        for _ in 0..kind.length() {
            if Some(end) == group {
                break;
            }
            guess(end, &mut found);
            if end == text.len() {
                break;
            }
            let (next, len) = self.char_at(text, end);
            if !kind.is_like(next) {
                break;
            }
            end += len;
        }
        if found.is_empty() {
            guess(end, &mut found);
        }
        found
    }

    /// Splits a line into words the way MeCab does: the cheapest way through
    /// all that are possible. Each with what the dictionary says about it
    /// (part of speech, …, reading, pronunciation), and whether it knows it.
    pub fn split<'a>(&'a self, text: &'a str) -> Vec<(&'a str, &'a str, bool)> {
        let kinds = u16_at(&self.costs, 0) as usize;
        let mut nodes = vec![Node::default()];
        let mut ending: Vec<Vec<usize>> = vec![Vec::new(); text.len() + 1];
        ending[0].push(0);
        // (Of ways that cost the same, MeCab takes the one it found last.)
        let join = |nodes: &[Node], ending: &[usize], n: &mut Node| {
            let best = ending.iter().rev().map(|&b| (nodes[b].cost + i64::from(u16_at(&self.costs, 4 + (nodes[b].right as usize + kinds * n.left as usize) * 2) as i16), b)).min_by_key(|(cost, _)| *cost);
            if let Some((cost, before)) = best {
                (n.cost, n.before) = (n.cost + cost, before);
            }
        };
        for at in 0..text.len() {
            if ending[at].is_empty() {
                continue;
            }
            for mut n in self.words_at(text, at).into_iter().rev() {
                join(&nodes, &ending[at], &mut n);
                ending[n.end].push(nodes.len());
                nodes.push(n);
            }
        }
        let mut last = Node::default();
        if let Some(e) = ending.iter().rev().find(|e| !e.is_empty()) {
            join(&nodes, e, &mut last);
        }
        let mut words = Vec::new();
        let mut at = last.before;
        while at != 0 {
            let n = &nodes[at];
            words.push((&text[n.start..n.end], n.note.map_or_else(|| self.unknown.note(n.guess), |note| self.known.note(note)), n.note.is_some()));
            at = n.before;
        }
        words.reverse();
        words
    }
}

/// The player's own copy, and where MeCab has one on the systems that use it.
fn places() -> Vec<PathBuf> {
    let mut all = vec![crate::lang::data_dir("ja")];
    if cfg!(windows) {
        return all;
    }
    for base in ["/usr/lib/mecab/dic", "/usr/lib64/mecab/dic", "/usr/share/mecab/dic", "/var/lib/mecab/dic", "/opt/homebrew/lib/mecab/dic", "/usr/local/lib/mecab/dic"] {
        all.extend(["ipadic", "mecab-ipadic", "ipadic-utf8", "mecab-ipadic-utf8"].map(|d| Path::new(base).join(d)));
    }
    all
}

/// The dictionary: the system's, or the player's own, which can be fetched
/// (13 MB) the first time there is something to read. It needs 50 MB of
/// memory, so it isn't kept for longer than it is used.
pub async fn dictionary(fetch: bool) -> Result<Arc<Dictionary>, String> {
    let open = || tokio::task::spawn_blocking(|| places().iter().find_map(|p| Dictionary::open(p)).map(Arc::new));
    if let Ok(Some(d)) = open().await {
        return Ok(d);
    }
    if !fetch {
        return Err("The Japanese dictionary isn't there".into());
    }
    let packed = crate::lang::fetch(SOURCE).await.map_err(|e| format!("Couldn't download the Japanese dictionary: {e}"))?;
    let dir = crate::lang::data_dir("ja");
    let unpacked = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir)?;
        for (name, bytes) in untar(&packed)? {
            // (Its licence belongs to it.)
            if let Some(file) = name.rsplit('/').next().filter(|f| FILES.contains(f) || *f == "COPYING") {
                std::fs::write(dir.join(file), bytes)?;
            }
        }
        std::io::Result::Ok(())
    });
    match unpacked.await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(format!("Couldn't unpack the Japanese dictionary: {e}")),
        Err(e) => return Err(e.to_string()),
    }
    open().await.ok().flatten().ok_or_else(|| "The Japanese dictionary is damaged".into())
}

/// The files in a `.tar.gz`.
fn untar(packed: &[u8]) -> std::io::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read;
    const BLOCK: usize = 512;
    let mut all = Vec::new();
    flate2::read::GzDecoder::new(packed).read_to_end(&mut all)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b.split(|b| *b == 0).next().unwrap_or_default()).trim().to_string();
    let mut files = Vec::new();
    let mut at = 0;
    while let Some(head) = all.get(at..at + BLOCK).filter(|h| h[0] != 0) {
        let size = usize::from_str_radix(&text(&head[124..136]), 8).unwrap_or(0);
        let from = at + BLOCK;
        if matches!(head[156], b'0' | 0) {
            files.push((text(&head[..100]), all.get(from..from + size).unwrap_or_default().to_vec()));
        }
        at = from + size.div_ceil(BLOCK) * BLOCK;
    }
    Ok(files)
}

// ── Latin letters ─────────────────────────────────────────────────────────────

const KANA: &str = "あa いi うu えe おo かka きki くku けke こko がga ぎgi ぐgu げge ごgo さsa しshi すsu せse そso ざza じji ずzu ぜze ぞzo \
    たta ちchi つtsu てte とto だda ぢji づzu でde どdo なna にni ぬnu ねne のno はha ひhi ふfu へhe ほho ばba びbi ぶbu べbe ぼbo ぱpa ぴpi ぷpu ぺpe ぽpo \
    まma みmi むmu めme もmo やya ゆyu よyo らra りri るru れre ろro わwa ゐi ゑe をwo んn ゔvu ぁa ぃi ぅu ぇe ぉo ゃya ゅyu ょyo ゎwa ゕka ゖke";

fn kana(c: char) -> Option<&'static str> {
    static ALL: std::sync::LazyLock<std::collections::HashMap<char, &str>> =
        std::sync::LazyLock::new(|| KANA.split_whitespace().filter_map(|k| k.chars().next().map(|c| (c, &k[c.len_utf8()..]))).collect());
    let c = if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60)? } else { c };
    ALL.get(&c).copied()
}

/// Two kana that are one sound: きゃ, フィ, チェ.
fn together(a: char, b: char) -> Option<String> {
    let (first, small) = (kana(a)?, "ゃゅょぁぃぅぇぉゎャュョァィゥェォヮ".contains(b).then(|| kana(b))??);
    let stem = &first[..first.len() - 1];
    let katakana = ('ァ'..='ヶ').contains(&a);
    Some(match (first, small) {
        ("shi" | "chi" | "ji", "ya" | "yu" | "yo") => format!("{stem}{}", &small[1..]),
        ("ki" | "gi" | "ni" | "hi" | "bi" | "pi" | "mi" | "ri" | "fu" | "vu", "ya" | "yu" | "yo") | ("te" | "de", "yu") => format!("{stem}{small}"),
        ("fu" | "vu", "a" | "i" | "e" | "o") | ("tsu", "a" | "i" | "e" | "o") | ("shi" | "chi" | "ji", "e") => format!("{stem}{small}"),
        ("u", "i" | "e" | "o") if a != 'ぅ' && a != 'ゥ' => format!("w{small}"),
        ("ku" | "gu", "a" | "i" | "e" | "o" | "wa") => format!("{stem}w{}", small.trim_start_matches('w')),
        ("i", "e") if a != 'ぃ' && a != 'ィ' => "ye".into(),
        // (In hiragana, とぅ is a long と.)
        ("te" | "de", "i") | ("to" | "do", "u") if katakana => format!("{stem}{small}"),
        _ => return None,
    })
}

/// A line whose kanji have been replaced by their readings, in Latin letters.
/// Everything that isn't kana stays, with the signs people type.
pub fn romaji(line: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut open = false;
    let mut doubled = false;
    let mut i = 0;
    while i < c.len() {
        let one = c[i];
        let pair = c.get(i + 1).and_then(|b| together(one, *b));
        if matches!(one, 'っ' | 'ッ') {
            doubled = true;
        } else if let Some(sound) = pair.as_deref().or_else(|| kana(one)) {
            // っ doubles the sound after it. At the end of a cry (あっ), or
            // before a vowel (まっいっか), it is only a stop.
            let first = sound.chars().next().unwrap_or('a');
            if std::mem::take(&mut doubled) && !"aiueon".contains(first) {
                out.push(if sound.starts_with("ch") { 't' } else { first });
            }
            // しんいち isn't しにち.
            if "aiueoy".contains(first) && i > 0 && matches!(c[i - 1], 'ん' | 'ン') {
                out.push('\'');
            }
            out.push_str(sound);
            i += usize::from(pair.is_some());
        } else {
            doubled = false;
            match one {
                'ー' => out.extend(out.chars().last().filter(|v| "aiueo".contains(*v))),
                '〜' | '～' | '〰' => out.push('~'),
                'ゝ' | 'ヽ' => out.push_str(i.checked_sub(1).and_then(|p| kana(c[p])).unwrap_or("")),
                '「' | '『' | '“' => out.push('“'),
                '」' | '』' | '”' => out.push('”'),
                '"' => {
                    open = !open;
                    out.push(if open { '“' } else { '”' });
                }
                '・' | '\u{3000}' => out.push(' '),
                '、' => out.push(','),
                '。' => out.push('.'),
                '…' => out.push_str("..."),
                '‥' => out.push_str(".."),
                '！'..='～' => out.extend(char::from_u32(one as u32 - 0xfee0)),
                other => out.push(other),
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_become_the_letters_people_type() {
        for (kana, letters) in [
            ("ほしぞら お みあげた", "hoshizora o miageta"),
            ("きょう わ ちょっと", "kyou wa chotto"),
            ("まっちゃ いっしょ みっつ", "matcha issho mittsu"),
            ("しんいち ほんや かんぱい", "shin'ichi hon'ya kanpai"),
            ("パーティー フィナーレ チェンジ ヴァイオリン シェア", "paatii finaare chenji vaiorin shea"),
            ("ゔぁ ゔゅ ゔ", "va vyu vu"),
            ("ありがとぅ なぁ うわぁ うぉー", "arigatou naa uwaa woo"),
            ("あっ まっいっか ンー", "a maikka n"),
            ("ア・ラ「ねぇ」、もう！？…", "a ra“nee”,mou!?..."),
            ("ＯＫ baby ♪", "OK baby ♪"),
        ] {
            assert_eq!(romaji(kana), letters, "{kana}");
        }
    }

    #[test]
    fn words_are_split_and_read_in_context() {
        // (Only where there is a dictionary.)
        let Some(d) = places().iter().find_map(|p| Dictionary::open(p)) else { return };
        let read = |text: &str| d.split(text).into_iter().map(|(word, note, known)| (word.to_string(), note.split(',').nth(7).unwrap_or("").to_string(), known)).collect::<Vec<_>>();
        let word = |a: &str, b: &str, known| (a.to_string(), b.to_string(), known);
        assert_eq!(read("夜空を眺めて"), [word("夜空", "ヨゾラ", true), word("を", "ヲ", true), word("眺め", "ナガメ", true), word("て", "テ", true)]);
        // What it doesn't know is a word of its own.
        assert_eq!(read("Zzqx行う"), [word("Zzqx", "", false), word("行う", "オコナウ", true)]);
        assert_eq!(read(""), []);
        assert_eq!(d.split("  𠮟 ").len(), 1);
    }
}

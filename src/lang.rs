//! Languages: telling which one a song is in, how it is pronounced, and
//! translating it.
//!
//! Every language's lyrics are shown. What some of them need on top (the
//! Chinese reading dictionary, a font) is downloaded once a song in that
//! language turns up, and never for languages that aren't in the library.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use crate::lyrics::Ruby;

// ── Names ─────────────────────────────────────────────────────────────────────

/// Languages lyrics can be translated to (code, name), by name.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("af", "Afrikaans"), ("sq", "Albanian"), ("am", "Amharic"), ("ar", "Arabic"), ("hy", "Armenian"), ("as", "Assamese"),
    ("az", "Azerbaijani"), ("eu", "Basque"), ("be", "Belarusian"), ("bn", "Bengali"), ("bho", "Bhojpuri"), ("bs", "Bosnian"),
    ("bg", "Bulgarian"), ("ca", "Catalan"), ("ceb", "Cebuano"), ("zh-CN", "Chinese (Simplified)"), ("zh-TW", "Chinese (Traditional)"),
    ("co", "Corsican"), ("hr", "Croatian"), ("cs", "Czech"), ("da", "Danish"), ("nl", "Dutch"), ("en", "English"), ("eo", "Esperanto"),
    ("et", "Estonian"), ("tl", "Filipino"), ("fi", "Finnish"), ("fr", "French"), ("fy", "Frisian"), ("gl", "Galician"),
    ("ka", "Georgian"), ("de", "German"), ("el", "Greek"), ("gu", "Gujarati"), ("ht", "Haitian Creole"), ("ha", "Hausa"),
    ("haw", "Hawaiian"), ("iw", "Hebrew"), ("hi", "Hindi"), ("hmn", "Hmong"), ("hu", "Hungarian"), ("is", "Icelandic"),
    ("ig", "Igbo"), ("id", "Indonesian"), ("ga", "Irish"), ("it", "Italian"), ("ja", "Japanese"), ("jw", "Javanese"),
    ("kn", "Kannada"), ("kk", "Kazakh"), ("km", "Khmer"), ("rw", "Kinyarwanda"), ("ko", "Korean"), ("ku", "Kurdish"),
    ("ky", "Kyrgyz"), ("lo", "Lao"), ("la", "Latin"), ("lv", "Latvian"), ("lt", "Lithuanian"), ("lb", "Luxembourgish"),
    ("mk", "Macedonian"), ("mg", "Malagasy"), ("ms", "Malay"), ("ml", "Malayalam"), ("mt", "Maltese"), ("mi", "Maori"),
    ("mr", "Marathi"), ("mn", "Mongolian"), ("my", "Myanmar (Burmese)"), ("ne", "Nepali"), ("no", "Norwegian"), ("or", "Odia"),
    ("ps", "Pashto"), ("fa", "Persian"), ("pl", "Polish"), ("pt", "Portuguese"), ("pa", "Punjabi"), ("ro", "Romanian"),
    ("ru", "Russian"), ("sm", "Samoan"), ("sa", "Sanskrit"), ("gd", "Scots Gaelic"), ("sr", "Serbian"), ("st", "Sesotho"),
    ("sn", "Shona"), ("sd", "Sindhi"), ("si", "Sinhala"), ("sk", "Slovak"), ("sl", "Slovenian"), ("so", "Somali"),
    ("es", "Spanish"), ("su", "Sundanese"), ("sw", "Swahili"), ("sv", "Swedish"), ("tg", "Tajik"), ("ta", "Tamil"), ("tt", "Tatar"),
    ("te", "Telugu"), ("th", "Thai"), ("tr", "Turkish"), ("tk", "Turkmen"), ("uk", "Ukrainian"), ("ur", "Urdu"), ("ug", "Uyghur"),
    ("uz", "Uzbek"), ("vi", "Vietnamese"), ("cy", "Welsh"), ("xh", "Xhosa"), ("yi", "Yiddish"), ("yo", "Yoruba"), ("zu", "Zulu"),
];

pub fn name(code: &str) -> &'static str {
    match code {
        "zh" => "Chinese",
        "he" => "Hebrew",
        _ => LANGUAGES.iter().find(|(c, _)| *c == code).map_or("Another language", |(_, n)| n),
    }
}

/// The language to translate to: the one chosen, or the system's.
pub fn target() -> String {
    let cfg = crate::config::get();
    if cfg.translate_to != "auto" {
        return cfg.translate_to.clone();
    }
    let sys = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_default();
    let region = sys.split('.').next().unwrap_or("").replace('_', "-");
    let code = region.split('-').next().unwrap_or("").to_string();
    let code = match (code.as_str(), region.as_str()) {
        ("zh", "zh-TW" | "zh-HK") => "zh-TW".into(),
        ("zh", _) => "zh-CN".into(),
        ("nb" | "nn", _) => "no".into(),
        ("he", _) => "iw".into(),
        _ => code,
    };
    if LANGUAGES.iter().any(|(c, _)| *c == code) { code } else { "en".into() }
}

/// Whether lyrics in `lang` are already in the language translated to.
pub fn same(lang: &str, target: &str) -> bool {
    lang == target || lang.split('-').next() == target.split('-').next() || (lang == "he" && target == "iw")
}

// ── Which language ────────────────────────────────────────────────────────────

pub fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}') && !matches!(c, '・' | 'ー')
}

pub fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

pub fn is_hangul(c: char) -> bool {
    matches!(c, '\u{ac00}'..='\u{d7a3}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}')
}

/// Whether a text runs from right to left. Its first letter decides.
pub fn right_to_left(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'))
}

/// Which of Japanese, Korean and Chinese a text is in, if any. Songs in them
/// mix in a lot of English, so a modest share of the letters is enough.
fn detect_cjk(text: &str) -> Option<&'static str> {
    let (mut letters, mut kana, mut han, mut hangul) = (0usize, 0usize, 0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        kana += is_kana(c) as usize;
        han += is_han(c) as usize;
        hangul += is_hangul(c) as usize;
    }
    let share = |n: usize, percent: usize| n > 0 && n * 100 >= letters * percent;
    // Only Japanese has kana. (One の in a Chinese text is decoration.)
    if share(kana + han, 10) && kana * 100 >= (kana + han) * 5 {
        Some("ja")
    } else if share(hangul, 10) {
        Some("ko")
    } else if share(han, 15) {
        Some("zh")
    } else {
        None
    }
}

/// The language of a song's lyrics.
pub fn detect(text: &str) -> Option<&'static str> {
    if let Some(cjk) = detect_cjk(text) {
        return Some(cjk);
    }
    let info = whatlang::detect(text)?;
    use whatlang::Lang::*;
    let code = match info.lang() {
        Eng => "en", Spa => "es", Por => "pt", Fra => "fr", Deu => "de", Ita => "it", Nld => "nl", Swe => "sv", Dan => "da", Nob => "no",
        Fin => "fi", Est => "et", Lav => "lv", Lit => "lt", Pol => "pl", Ces => "cs", Slk => "sk", Slv => "sl", Hrv => "hr", Ron => "ro",
        Hun => "hu", Tur => "tr", Aze => "az", Vie => "vi", Ind => "id", Jav => "jw", Tgl => "tl", Afr => "af", Cat => "ca", Lat => "la",
        Epo => "eo", Uzb => "uz", Tuk => "tk", Zul => "zu", Sna => "sn",
        Rus => "ru", Ukr => "uk", Bel => "be", Bul => "bg", Srp => "sr", Mkd => "mk", Ell => "el", Kat => "ka", Hye => "hy",
        Ara => "ar", Pes => "fa", Urd => "ur", Heb => "he", Yid => "yi",
        Hin => "hi", Mar => "mr", Nep => "ne", Ben => "bn", Pan => "pa", Guj => "gu", Ori => "or", Tam => "ta", Tel => "te", Kan => "kn",
        Mal => "ml", Sin => "si", Tha => "th", Khm => "km", Mya => "my", Amh => "am", Jpn => "ja", Kor => "ko", Cmn => "zh",
        _ => return None,
    };
    // A script of its own is certain; Latin letters need enough text.
    (info.script() != whatlang::Script::Latin || info.is_reliable()).then_some(code)
}

/// The language a title or artist gives away by its script. Kanji alone
/// could be Japanese or Chinese, so they say nothing.
pub fn from_title(title: &str) -> Option<&'static str> {
    if title.chars().any(is_kana) {
        Some("ja")
    } else if title.chars().any(is_hangul) {
        Some("ko")
    } else {
        None
    }
}

// ── How to read it ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// Latin letters already.
    NotNeeded,
    Japanese,
    Korean,
    Chinese,
    /// Every letter has its spelling (`transliterate`).
    Letters,
    /// Vowels aren't written, or depend on the word: asks Google.
    Online,
    /// Nothing that reads it well enough to show.
    None,
}

pub fn reader(lang: &str) -> Reader {
    match lang {
        "ja" => Reader::Japanese,
        "ko" => Reader::Korean,
        "zh" => Reader::Chinese,
        "ru" | "uk" | "be" | "bg" | "sr" | "mk" | "el" | "ka" | "hy" => Reader::Letters,
        "ar" | "fa" | "ur" | "he" | "yi" | "hi" | "mr" | "ne" | "bn" | "pa" | "gu" | "or" | "ta" | "te" | "kn" | "ml" | "si" | "am" => Reader::Online,
        "th" | "km" | "my" | "lo" => Reader::None,
        _ => Reader::NotNeeded,
    }
}

/// What the switch for it is called.
pub fn pronunciation_name(lang: Option<&str>) -> &'static str {
    match lang {
        Some("ja") => "Romaji",
        Some("ko") => "Romaja",
        Some("zh") => "Pinyin",
        _ => "Pronunciation",
    }
}

/// Each letter and its spelling, for alphabets that are read as written.
const CYRILLIC: &str = "аa бb вv гg дd еe ёyo жzh зz иi йy кk лl мm нn оo пp рr сs тt уu фf хkh цts чch шsh щshch ъ ыy ь эe юyu яya";
const SOUTH_SLAVIC: &str = "жž хh цc чč шš јj љlj њnj џdž ђđ ћć ѓǵ ѕdz ќḱ ѐe ѝi";
const GREEK: &str = "αa άá βv γg δdh εe έé ζz ηi ήí θth ιi ίí ϊi ΐí κk λl μm νn ξx οo όó πp ρr σs ςs τt υi ύí ϋi ΰí φf χkh ψps ωo ώó";
/// Two letters that are one sound; `*`: at the beginning of a word.
const GREEK_PAIRS: &str = "ουou ούoú ειi είí οιi οίí υιi υίí αιe αίé μπmb ντnd γκng γγng γξnx γχnkh *μπb *ντd *γκg";
const GEORGIAN: &str = "აa ბb გg დd ეe ვv ზz თt იi კk ლl მm ნn ოo პp ჟzh რr სs ტt უu ფp ქk ღgh ყq შsh ჩch ცts ძdz წts ჭch ხkh ჯj ჰh";
const ARMENIAN: &str = "աa բb գg դd եe զz էe ըy թt ժzh իi լl խkh ծts կk հh ձdz ղgh ճch մm յy նn շsh ոo չch պp ջj ռrr սs վv տt րr ցts ւv փp քk օo ֆf ևev";

fn spelling_of(lang: &str) -> HashMap<char, &'static str> {
    let (base, own) = match lang {
        "uk" => (CYRILLIC, "гh иy єye іi їyi ґg"),
        "be" => (CYRILLIC, "гh еye іi ўw ґg"),
        "bg" => (CYRILLIC, "щsht ъa ѐe ѝi"),
        "sr" | "mk" => (CYRILLIC, SOUTH_SLAVIC),
        "el" => (GREEK, ""),
        "ka" => (GEORGIAN, ""),
        "hy" => (ARMENIAN, ""),
        _ => (CYRILLIC, ""),
    };
    [base, own].iter().flat_map(|t| t.split(' ')).filter_map(|e| e.chars().next().map(|c| (c, &e[c.len_utf8()..]))).collect()
}

/// Cyrillic, Greek, Georgian and Armenian in Latin letters, the way they
/// sound: Greek αυτό is "aftó", Russian ещё "yeshchyo".
pub fn transliterate(lang: &str, lines: &[String]) -> Vec<String> {
    let table = spelling_of(lang);
    let pairs: HashMap<&str, &str> = if lang == "el" { GREEK_PAIRS.split(' ').filter_map(|p| p.char_indices().find(|(_, c)| c.is_ascii_alphabetic() || "áéíóú".contains(*c)).map(|(at, _)| p.split_at(at))).collect() } else { HashMap::new() };
    lines.iter().map(|l| spell_line(lang, l, &table, &pairs)).collect()
}

fn spell_line(lang: &str, line: &str, table: &HashMap<char, &str>, pairs: &HashMap<&str, &str>) -> String {
    let c: Vec<char> = line.chars().collect();
    let low: Vec<char> = c.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < c.len() {
        let Some(letter) = table.get(&low[i]) else {
            out.push(c[i]);
            i += 1;
            continue;
        };
        let begins = i == 0 || !low[i - 1].is_alphabetic();
        let after = |set: &str| i > 0 && set.contains(low[i - 1]);
        let next = low.get(i + 1).copied().unwrap_or(' ');
        let mut used = 1;
        let mut sound = letter.to_string();
        match (lang, low[i]) {
            ("ru", 'е') if begins || after("аеёиоуыэюяйъь") => sound = "ye".into(),
            ("hy", 'ո') if next == 'ւ' => (sound, used) = ("u".into(), 2),
            ("hy", 'ո') if begins && next != 'վ' => sound = "vo".into(),
            ("hy", 'ե' | 'և') if begins || after("աեէըիոօ") => sound.insert(0, 'y'),
            // Before an e or i sound, γ is a y.
            ("el", 'γ') if "εέηήιίυύ".contains(next) || (next == 'α' && low.get(i + 2).is_some_and(|c| "ιί".contains(*c))) || (next == 'ο' && low.get(i + 2).is_some_and(|c| "ιί".contains(*c))) => sound = "y".into(),
            ("el", 'α' | 'ε' | 'η') if matches!(next, 'υ' | 'ύ') => {
                let voiced = low.get(i + 2).is_some_and(|c| "αάεέηήιίοόυύωώβγδζλμνρ".contains(*c));
                let vowel = if next == 'ύ' { match low[i] { 'α' => 'á', 'ε' => 'é', _ => 'í' } } else { sound.chars().next().unwrap_or('a') };
                (sound, used) = (format!("{vowel}{}", if voiced { 'v' } else { 'f' }), 2);
            }
            ("el", first) => {
                let pair: String = [first, next].iter().collect();
                let at_start = begins.then(|| pairs.get(format!("*{pair}").as_str())).flatten();
                if let Some(p) = at_start.or_else(|| pairs.get(pair.as_str())) {
                    (sound, used) = (p.to_string(), 2);
                }
            }
            _ => {}
        }
        // "YA" for a capital Я reads as shouting, unless the word shouts.
        if c[i].is_uppercase() {
            let shouts = [i.checked_sub(1), Some(i + used)].into_iter().flatten().filter_map(|j| c.get(j)).any(|c| c.is_uppercase());
            let mut s = sound.chars();
            sound = if shouts { sound.to_uppercase() } else { s.next().map(|f| f.to_uppercase().chain(s).collect()).unwrap_or_default() };
        }
        out.push_str(&sound);
        i += used;
    }
    out
}

// ── Downloads ─────────────────────────────────────────────────────────────────

pub fn data_dir(lang: &str) -> PathBuf {
    crate::system::data_dir().join("languages").join(lang)
}

/// The Chinese reading dictionary: phrases (音樂 is yīn yuè, 快樂 kuài lè),
/// single characters, and traditional → simplified for looking phrases up.
/// Each link names an exact version. All are free to use (MIT, Apache 2.0).
const CHINESE: [(&str, &str); 3] = [
    ("phrases.txt", "https://raw.githubusercontent.com/mozillazg/phrase-pinyin-data/99b9fa87503f6598c94dd7c083c170b71675410b/pinyin.txt"),
    ("characters.txt", "https://raw.githubusercontent.com/mozillazg/pinyin-data/5294a278fbb187bd8fe966b7e83151e0416f22b3/pinyin.txt"),
    ("simplified.txt", "https://raw.githubusercontent.com/BYVoid/OpenCC/553a89715de7a5dabcd5706b8987179e7fe82eec/data/dictionary/TSCharacters.txt"),
];

/// Bytes on disk of what was downloaded for a language; `None` if nothing.
pub fn downloaded(lang: &str) -> Option<u64> {
    let size: u64 = std::fs::read_dir(data_dir(lang)).ok()?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    (size > 0).then_some(size)
}

pub fn remove_download(lang: &str) {
    let dir = data_dir(lang);
    if dir.starts_with(data_dir("")) && dir != data_dir("") {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let out = crate::system::async_command("curl")
        .args(["--silent", "--show-error", "--fail", "--location", "--connect-timeout", "15", "--max-time", "600", url])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("could not run curl: {e}"))?;
    if !out.status.success() {
        return Err(crate::system::curl_error(&out.stderr));
    }
    Ok(out.stdout)
}

/// The dictionary, downloading it the first time.
async fn chinese() -> Result<Arc<Pinyin>, String> {
    static LOADED: Mutex<Option<Arc<Pinyin>>> = Mutex::new(None);
    if let Some(p) = LOADED.lock().unwrap().clone() {
        return Ok(p);
    }
    let dir = data_dir("zh");
    let mut texts = Vec::new();
    for (file, url) in CHINESE {
        let path = dir.join(file);
        texts.push(match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => {
                let bytes = fetch(url).await.map_err(|e| format!("Couldn't download the Chinese readings: {e}"))?;
                let text = String::from_utf8(bytes).map_err(|_| "The Chinese readings arrived damaged".to_string())?;
                crate::persist::write_atomic(&path, &text).map_err(|e| format!("could not write {}: {e}", path.display()))?;
                text
            }
        });
    }
    match Pinyin::parse(&texts[0], &texts[1], &texts[2]) {
        Some(p) => {
            let p = Arc::new(p);
            *LOADED.lock().unwrap() = Some(p.clone());
            Ok(p)
        }
        None => {
            remove_download("zh"); // damaged: fetched again next time
            Err("The Chinese readings are damaged; they will be downloaded again".into())
        }
    }
}

// ── Chinese ───────────────────────────────────────────────────────────────────

pub struct Pinyin {
    /// Simplified phrase → a reading per character.
    phrases: HashMap<Box<str>, Box<str>>,
    /// Character → its possible readings, commonest first, comma-separated.
    chars: HashMap<char, Box<str>>,
    simplified: HashMap<char, char>,
    /// Simplified characters that stand for several others (发: 發, 髮).
    merged: HashSet<char>,
}

/// The longest phrase looked for.
const LONGEST: usize = 8;

/// How these are nearly always read in songs when they stand alone; the
/// dictionary lists another reading first.
const ALONE: &[(char, &str)] = &[
    ('得', "de"), ('著', "zhe"), ('似', "sì"), ('弹', "tán"), ('彈', "tán"), ('薄', "bó"), ('长', "cháng"), ('長', "cháng"), ('尽', "jìn"), ('盡', "jìn"),
    ('谁', "shéi"), ('誰', "shéi"), ('处', "chù"), ('處', "chù"), ('曲', "qǔ"),
    ('们', "men"), ('們', "men"), ('沈', "chén"), ('祇', "zhǐ"), ('乾', "gān"),
];

/// What the phrase list has wrong or misses.
const CORRECTIONS: &[(&str, &str)] = &[
    ("无处", "wú chù"),
    ("用处", "yòng chù"),
    ("出处", "chū chù"),
    ("他处", "tā chù"),
    ("满处", "mǎn chù"),
    ("苦处", "kǔ chù"),
    ("难处", "nán chù"),
    ("错处", "cuò chù"),
    ("磅礡", "páng bó"),
    ("得到", "dé dào"),
    ("不得了", "bù dé liǎo"),
    ("缘分", "yuán fèn"),
    ("缘份", "yuán fèn"),
    ("相片", "xiàng piàn"),
    ("模糊", "mó hu"),
    ("流血", "liú xuè"),
    ("为甚么", "wèi shén me"),
    ("想得到", "xiǎng dé dào"),
    ("化为", "huà wéi"),
    ("变为", "biàn wéi"),
    ("福分", "fú fèn"),
    ("情分", "qíng fèn"),
    ("还我", "huán wǒ"),
    ("还你", "huán nǐ"),
    ("着了魔", "zháo le mó"),
    ("着了迷", "zháo le mí"),
    ("著名", "zhù míng"),
    ("著作", "zhù zuò"),
    ("沈阳", "shěn yáng"),
    ("乾坤", "qián kūn"),
    ("曲柳", "qū liǔ"),
];

/// Other ways of writing a character, tried when a phrase isn't listed.
const VARIANTS: &[(char, char)] = &[('著', '着'), ('沈', '沉')];

/// 重 before these means "again", read chóng.
const AGAIN: &str = "来來回头頭拾见見遇聚燃建游遊组組写寫放唱现現归歸塑读讀";

/// 得到 after these means "can …": 看得到 is kàn de dào.
const CAN: &str = "看找做听聽等办辦觉覺收买買碰摸追回赶趕猜遇见見感";

impl Pinyin {
    fn parse(phrases: &str, chars: &str, simplified: &str) -> Option<Pinyin> {
        let entries = |t: &str| -> Vec<(String, String)> {
            t.lines()
                .map(|l| l.split('#').next().unwrap_or("").trim())
                .filter_map(|l| l.split_once(':').map(|(a, b)| (a.trim().to_string(), b.trim().to_string())))
                .collect()
        };
        let simplified: HashMap<char, char> = simplified
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (a, b) = l.split_once('\t')?;
                Some((a.chars().next()?, b.chars().next()?))
            })
            .collect();
        let mut times: HashMap<char, u32> = HashMap::new();
        simplified.values().for_each(|c| *times.entry(*c).or_default() += 1);
        let p = Pinyin {
            // Of a phrase listed twice, the first is the usual reading.
            phrases: entries(phrases)
                .into_iter()
                .rev()
                .chain(CORRECTIONS.iter().map(|(k, v)| (k.to_string(), v.to_string())))
                .map(|(k, v)| (k.into_boxed_str(), v.into_boxed_str()))
                .collect(),
            chars: entries(chars)
                .into_iter()
                .filter_map(|(k, v)| {
                    let c = char::from_u32(u32::from_str_radix(k.strip_prefix("U+")?, 16).ok()?)?;
                    Some((c, v.into_boxed_str()))
                })
                .collect(),
            merged: times.into_iter().filter(|(_, n)| *n > 1).map(|(c, _)| c).collect(),
            simplified,
        };
        (p.phrases.len() > 10_000 && p.chars.len() > 10_000 && p.simplified.len() > 1_000).then_some(p)
    }

    /// A line in pieces, every Chinese character with its reading. Phrases
    /// decide first, the longest that fits: 音樂 is yīn yuè, not yīn lè.
    pub fn read(&self, line: &str) -> Vec<Ruby> {
        let text: Vec<char> = line.chars().collect();
        // Phrases are listed in simplified characters; readings of single
        // ones are looked up as written, since 發 and 髮 are both 发.
        let simple: Vec<char> = text.iter().map(|c| *self.simplified.get(c).unwrap_or(c)).collect();
        let mut out: Vec<Ruby> = Vec::new();
        let mut plain = String::new();
        let mut i = 0;
        while i < text.len() {
            if !is_han(text[i]) {
                plain.push(text[i]);
                i += 1;
                continue;
            }
            if !plain.is_empty() {
                out.push(Ruby { text: std::mem::take(&mut plain), reading: None });
            }
            // 慢慢地下 is "slowly falls", not 地下 "underground".
            let longest = if slowly(&text, i) { 1 } else { LONGEST };
            let run = simple[i..].iter().take(longest).take_while(|c| is_han(**c)).count();
            let phrase = (2..=run).rev().find_map(|n| {
                let key: String = simple[i..i + n].iter().collect();
                if key == "得到" && i > 0 && CAN.contains(text[i - 1]) {
                    return None;
                }
                let written = || text[i..i + n].iter().collect::<String>();
                let found = self.phrases.get(key.as_str()).or_else(|| self.phrases.get(written().as_str())).or_else(|| {
                    let other: String = key.chars().map(|c| VARIANTS.iter().find(|(a, _)| *a == c).map_or(c, |(_, b)| *b)).collect();
                    self.phrases.get(other.as_str())
                });
                let readings: Vec<&str> = found?.split_whitespace().collect();
                // 髮 and 發 look the same simplified: a phrase counts only if
                // the characters as written can be read that way.
                // A reading without a tone (ge, men) fits any of them.
                let possible = |c: char, r: &str| r.is_ascii() || self.chars.get(&c).is_none_or(|all| all.split(',').any(|x| x == r));
                let differs = |j: usize| text[i + j] != simple[i + j] && self.merged.contains(&simple[i + j]);
                let fits = readings.len() == n && (0..n).all(|j| !differs(j) || possible(text[i + j], readings[j]));
                fits.then_some(readings)
            });
            match phrase {
                Some(readings) => {
                    for r in readings {
                        out.push(Ruby { text: text[i].to_string(), reading: Some(r.to_string()) });
                        i += 1;
                    }
                }
                None => {
                    out.push(Ruby { text: text[i].to_string(), reading: self.alone(&text, i) });
                    i += 1;
                }
            }
        }
        if !plain.is_empty() {
            out.push(Ruby { text: plain, reading: None });
        }
        change_tones(&mut out);
        out
    }

    fn alone(&self, text: &[char], i: usize) -> Option<String> {
        let c = text[i];
        let before = i.checked_sub(1).map(|j| text[j]);
        let followed = text.get(i + 1).is_some_and(|n| is_han(*n));
        // 我得走了 "have to": after who has to, before doing it.
        if c == '得' && followed && text[i + 1] != '了' && before.is_some_and(|b| "我你您他她它们們就还還总總也都非必只可真".contains(b)) {
            return Some("děi".into());
        }
        // 不就得了 "that's enough", and 得 with nothing before it to describe.
        if c == '得' && (text.get(i + 1) == Some(&'了') || before.is_none_or(|b| !is_han(b))) {
            return Some("dé".into());
        }
        if c == '重' && text.get(i + 1).is_some_and(|n| AGAIN.contains(*n)) {
            return Some("chóng".into());
        }
        if slowly(text, i) {
            return Some("de".into());
        }
        ALONE.iter().find(|(a, _)| *a == c).map(|(_, r)| r.to_string()).or_else(|| self.chars.get(&c).and_then(|r| r.split(',').next()).map(str::to_string))
    }
}

/// Whether the character at `i` is the ending in 慢慢地 "slowly": a 地 after a
/// doubled word.
fn slowly(text: &[char], i: usize) -> bool {
    text[i] == '地' && i >= 2 && text[i - 1] == text[i - 2]
}

/// 不 is bú before a fourth tone; 一 is yí before a fourth tone and yì before
/// the others, except where it counts (第一, 十一) or ends a word (唯一).
fn change_tones(line: &mut [Ruby]) {
    const COUNTS: &str = "第十初唯惟统統万萬之其专專单單归歸合划劃如逐零〇";
    const NUMBERS: &str = "一二三四五六七八九十月号號";
    let is = |r: &Ruby, set: &str| r.text.chars().next().is_some_and(|c| set.contains(c));
    for i in 0..line.len() {
        let next = line.get(i + 1).and_then(|n| n.reading.as_deref());
        let falling = next.is_some_and(|r| r == "ge" || r.contains(['à', 'è', 'ì', 'ò', 'ù', 'ǜ']));
        let reading = match line[i].text.as_str() {
            "不" => if falling { "bú" } else { "bù" },
            "一" if next.is_none() || is(&line[i + 1], NUMBERS) || (i > 0 && is(&line[i - 1], COUNTS)) => "yī",
            "一" => if falling { "yí" } else { "yì" },
            _ => continue,
        };
        line[i].reading = Some(reading.into());
    }
}

/// Pinyin over the characters of each line.
pub async fn pinyin(lines: &[String]) -> Result<Vec<Vec<Ruby>>, String> {
    let p = chinese().await?;
    Ok(lines.iter().map(|l| p.read(l)).collect())
}

/// The readings alone, as a line of text.
pub fn spell_out(pieces: &[Ruby]) -> String {
    let mut out = String::new();
    for p in pieces {
        match &p.reading {
            Some(r) => {
                if out.chars().last().is_some_and(|c| c.is_alphanumeric()) {
                    out.push(' ');
                }
                out.push_str(r);
            }
            None => {
                for c in p.text.chars() {
                    let c = match c {
                        '，' | '、' => ',',
                        '。' => '.',
                        '！' => '!',
                        '？' => '?',
                        '：' => ':',
                        '；' => ';',
                        '（' => '(',
                        '）' => ')',
                        '「' | '」' | '『' | '』' | '“' | '”' => '"',
                        '\u{3000}' => ' ',
                        c => c,
                    };
                    if c.is_alphanumeric() && out.chars().last().is_some_and(|l| l.is_alphanumeric() && !l.is_ascii() || is_reading_end(&out)) && !out.ends_with(' ') && p.text.starts_with(c) {
                        out.push(' ');
                    }
                    out.push(c);
                    if matches!(c, ',' | '!' | '?' | ':' | ';') {
                        out.push(' ');
                    }
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_reading_end(out: &str) -> bool {
    out.chars().last().is_some_and(char::is_alphabetic)
}

// ── Google Translate ──────────────────────────────────────────────────────────

/// What came back for one request: the text, and how the original is read.
struct Answer {
    translated: String,
    read: String,
}

async fn ask_google(text: &str, from: &str, to: &str) -> Result<Answer, String> {
    use tokio::io::AsyncWriteExt;
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl={from}&tl={to}&dt=t&dt=rm&dj=1");
    // The lyrics go in the request's body: as part of the link, a page of
    // Japanese would be too long.
    let mut child = crate::system::async_command("curl")
        .args(["--silent", "--show-error", "--fail", "--max-time", "20", "--data-urlencode", "q@-", &url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).await.map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(crate::system::curl_error(&out.stderr));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| "Google Translate gave an unexpected answer".to_string())?;
    let join = |key: &str| -> String { v["sentences"].as_array().into_iter().flatten().filter_map(|s| s[key].as_str()).collect() };
    Ok(Answer { translated: join("trans"), read: join("src_translit") })
}

/// Sends lines in as few requests as fit, and makes sure each answer still
/// belongs to its line. `read` asks for the pronunciation instead.
async fn google(lines: &[String], from: &str, to: &str, read: bool) -> Result<Vec<String>, String> {
    // A chorus is sent once.
    let mut unique: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| l.chars().any(char::is_alphabetic)).collect();
    unique.sort_unstable();
    unique.dedup();
    let mut known: HashMap<String, String> = HashMap::new();
    let mut todo: Vec<Vec<&str>> = Vec::new();
    let mut size = 0;
    for l in unique {
        if todo.is_empty() || size + l.len() > 3500 {
            todo.push(Vec::new());
            size = 0;
        }
        size += l.len() + 1;
        todo.last_mut().unwrap().push(l);
    }
    while let Some(part) = todo.pop() {
        let answer = ask_google(&part.join("\n"), from, to).await?;
        let text = if read { answer.read } else { answer.translated };
        let got: Vec<&str> = text.split('\n').map(str::trim).collect();
        if got.len() == part.len() {
            known.extend(part.iter().zip(got).map(|(a, b)| (a.to_string(), b.to_string())));
        } else if part.len() > 1 {
            // Lines were merged: ask again in halves.
            let (a, b) = part.split_at(part.len() / 2);
            todo.push(a.to_vec());
            todo.push(b.to_vec());
        } else {
            known.insert(part[0].to_string(), text.replace('\n', " "));
        }
    }
    Ok(lines.iter().map(|l| known.get(l.trim()).cloned().unwrap_or_default()).collect())
}

/// Each line in another language; empty where that adds nothing.
pub async fn translate(lines: &[String], from: Option<&str>, to: &str) -> Result<Vec<String>, String> {
    let from = match from {
        Some("zh") => "zh-CN",
        Some("he") => "iw",
        Some(l) => l,
        None => "auto",
    };
    let out = google(lines, from, to, false).await.map_err(|e| format!("Couldn't translate: {e}"))?;
    Ok(out.into_iter().zip(lines).map(|(t, l)| if t.eq_ignore_ascii_case(l.trim()) { String::new() } else { t }).collect())
}

pub async fn read_online(lines: &[String], lang: &str) -> Result<Vec<String>, String> {
    google(lines, if lang == "he" { "iw" } else { lang }, "en", true).await.map_err(|e| format!("Couldn't look up the pronunciation: {e}"))
}

// ── Fonts ─────────────────────────────────────────────────────────────────────

/// Fonts for scripts the system may lack: (language, file, link).
const FONTS: &[(&str, &str, &str)] = &[
    ("ja", "NotoSansJP.ttf", "notosansjp/NotoSansJP%5Bwght%5D.ttf"),
    ("ko", "NotoSansKR.ttf", "notosanskr/NotoSansKR%5Bwght%5D.ttf"),
    ("zh", "NotoSansSC.ttf", "notosanssc/NotoSansSC%5Bwght%5D.ttf"),
    ("th", "NotoSansThai.ttf", "notosansthai/NotoSansThai%5Bwdth,wght%5D.ttf"),
    ("ar", "NotoSansArabic.ttf", "notosansarabic/NotoSansArabic%5Bwdth,wght%5D.ttf"),
    ("fa", "NotoSansArabic.ttf", "notosansarabic/NotoSansArabic%5Bwdth,wght%5D.ttf"),
    ("ur", "NotoSansArabic.ttf", "notosansarabic/NotoSansArabic%5Bwdth,wght%5D.ttf"),
    ("he", "NotoSansHebrew.ttf", "notosanshebrew/NotoSansHebrew%5Bwdth,wght%5D.ttf"),
    ("hi", "NotoSansDevanagari.ttf", "notosansdevanagari/NotoSansDevanagari%5Bwdth,wght%5D.ttf"),
    ("mr", "NotoSansDevanagari.ttf", "notosansdevanagari/NotoSansDevanagari%5Bwdth,wght%5D.ttf"),
    ("ne", "NotoSansDevanagari.ttf", "notosansdevanagari/NotoSansDevanagari%5Bwdth,wght%5D.ttf"),
    ("bn", "NotoSansBengali.ttf", "notosansbengali/NotoSansBengali%5Bwdth,wght%5D.ttf"),
    ("ta", "NotoSansTamil.ttf", "notosanstamil/NotoSansTamil%5Bwdth,wght%5D.ttf"),
    ("te", "NotoSansTelugu.ttf", "notosanstelugu/NotoSansTelugu%5Bwdth,wght%5D.ttf"),
    ("kn", "NotoSansKannada.ttf", "notosanskannada/NotoSansKannada%5Bwdth,wght%5D.ttf"),
    ("ml", "NotoSansMalayalam.ttf", "notosansmalayalam/NotoSansMalayalam%5Bwdth,wght%5D.ttf"),
    ("gu", "NotoSansGujarati.ttf", "notosansgujarati/NotoSansGujarati%5Bwdth,wght%5D.ttf"),
    ("pa", "NotoSansGurmukhi.ttf", "notosansgurmukhi/NotoSansGurmukhi%5Bwdth,wght%5D.ttf"),
    ("si", "NotoSansSinhala.ttf", "notosanssinhala/NotoSansSinhala%5Bwdth,wght%5D.ttf"),
    ("ka", "NotoSansGeorgian.ttf", "notosansgeorgian/NotoSansGeorgian%5Bwdth,wght%5D.ttf"),
    ("hy", "NotoSansArmenian.ttf", "notosansarmenian/NotoSansArmenian%5Bwdth,wght%5D.ttf"),
    ("am", "NotoSansEthiopic.ttf", "notosansethiopic/NotoSansEthiopic%5Bwdth,wght%5D.ttf"),
    ("km", "NotoSansKhmer.ttf", "notosanskhmer/NotoSansKhmer%5Bwdth,wght%5D.ttf"),
    ("my", "NotoSansMyanmar.ttf", "notosansmyanmar/NotoSansMyanmar%5Bwdth,wght%5D.ttf"),
];

/// A font for `lang` when the system has none that can show it: from disk,
/// or downloaded. `None` when nothing is needed.
pub async fn missing_font(lang: &str) -> Option<Vec<u8>> {
    let (_, file, link) = FONTS.iter().find(|(l, ..)| *l == lang)?;
    let path = data_dir(lang).join(file);
    if let Ok(bytes) = std::fs::read(&path) {
        return Some(bytes);
    }
    // Windows and macOS come with fonts for all of these.
    if !cfg!(target_os = "linux") {
        return None;
    }
    let have = crate::system::async_command("fc-list").args([&format!(":lang={lang}"), "family"]).stdin(Stdio::null()).output().await.ok()?;
    if !have.stdout.is_empty() {
        return None;
    }
    let bytes = fetch(&format!("https://raw.githubusercontent.com/google/fonts/main/ofl/{link}")).await.ok()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(&path, &bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_languages_apart() {
        // Invented lines.
        for (text, lang) in [
            ("窓の外に雨が降る\nOh yeah, stay with me", "ja"),
            ("창밖에 비가 내려요\nStay with me tonight, baby don't you go away", "ko"),
            ("窗外正下著雨\nStay with me", "zh"),
            ("За окном идёт дождь, останься со мной до утра", "ru"),
            ("За вікном іде дощ, залишся зі мною до ранку", "uk"),
            ("Βρέχει έξω από το παράθυρο, μείνε μαζί μου", "el"),
            ("ฝนตกอยู่นอกหน้าต่าง อยู่กับฉันนะ", "th"),
            ("المطر ينزل خارج النافذة ابق معي حتى الصباح", "ar"),
            ("खिड़की के बाहर बारिश हो रही है मेरे साथ रहो", "hi"),
            ("The rain is falling outside of my window and I wish that you would stay with me tonight", "en"),
            ("La lluvia cae detrás de mi ventana y quiero que te quedes conmigo hasta la mañana, porque nadie me ha hablado nunca como hablas tú cuando llega la noche y todo está en silencio", "es"),
        ] {
            assert_eq!(detect(text), Some(lang), "{text}");
        }
        assert_eq!(detect("♪ 123"), None);
        // One decorative の doesn't make a Chinese song Japanese.
        assert_eq!(detect("夏天の風輕輕吹過了河岸邊的那一棵老樹我們坐在樹下唱歌"), Some("zh"));
    }

    #[test]
    fn titles_only_say_what_is_certain() {
        assert_eq!(from_title("【Someone】アイ"), Some("ja"));
        assert_eq!(from_title("GROUP (그룹) - Song"), Some("ko"));
        // Kanji alone: Japanese and Chinese titles look the same.
        assert_eq!(from_title("【Someone】初夏 (Shoka)"), None);
    }

    #[test]
    fn letters_are_spelled_as_they_sound() {
        // Invented lines.
        for (lang, line, want) in [
            ("ru", "Я смотрю на звёзды, тихая ночь, моё", "Ya smotryu na zvyozdy, tikhaya noch, moyo"),
            ("ru", "Ещё поёт. Съел, если есть", "Yeshchyo poyot. Syel, yesli yest"),
            ("uk", "ЩО її гріє", "SHCHO yiyi hriye"),
            ("bg", "Щастие къща", "Shtastie kashta"),
            ("sr", "Љубав њежна, ђак жели ћуп", "Ljubav nježna, đak želi ćup"),
            ("el", "Αυτό είναι το παιδί μου και η αύρα", "Aftó íne to pedhí mou ke i ávra"),
            ("el", "Μπορεί να γυρίσει, πάντα γελάει", "Borí na yirísi, pánda yelái"),
            ("ka", "შენ ხარ", "shen khar"),
            ("hy", "Որ երբ ուր", "Vor yerb ur"),
            ("ru", "love песня", "love pesnya"),
        ] {
            assert_eq!(transliterate(lang, &[line.to_string()]), [want]);
        }
    }

    fn small() -> Pinyin {
        let phrases = "音乐: yīn yuè\n快乐: kuài lè\n银行: yín háng\n觉得: jué de\n睡觉: shuì jiào\n重新: chóng xīn\n长大: zhǎng dà\n了无: liǎo wú\n发端: fā duān\n是不是: shì bú shì\n一个: yí gè\n得到: dé dào\n睡着: shuì zháo\n沉重: chén zhòng\n这个: zhè ge\n地下: dì xià\n";
        let chars = "U+97F3: yīn # 音\nU+6A02: lè,yuè # 樂\nU+4E50: lè # 乐\nU+7684: de # 的\nU+6211: wǒ\nU+5F97: dé,de,děi\nU+8D70: zǒu\nU+4E86: le,liǎo\nU+4EBA: rén\nU+9577: zhǎng\nU+8DEF: lù\nU+5F88: hěn\nU+9AEE: fà,fǎ\nU+7AEF: duān\nU+8655: chǔ,chù\nU+7121: wú\nU+767C: fā\nU+53D1: fā,fà\nU+9577: zhǎng\nU+6162: màn\nU+5730: dì\nU+610F: yì\nU+65B0: xīn\nU+88E1: lǐ\nU+6700: zuì\nU+8DD1: pǎo\nU+5FEB: kuài\nU+4E00: yī\nU+4E0D: bù\nU+4F86: lái\nU+91CD: zhòng,chóng\nU+770B: kàn\nU+5230: dào\nU+552F: wéi\nU+500B: gè\nU+5C31: jiù\nU+8981: yào\nU+4E0B: xià\n";
        let simple = "樂\t乐\n銀\t银\n覺\t觉\n長\t长\n無\t无\n個\t个\n這\t这\n髮\t发\n發\t发\n";
        let mut p = Pinyin { phrases: HashMap::new(), chars: HashMap::new(), simplified: HashMap::new(), merged: HashSet::new() };
        for l in phrases.lines() {
            let (k, v) = l.split_once(": ").unwrap();
            p.phrases.insert(k.into(), v.into());
        }
        for l in chars.lines() {
            let (k, v) = l.split('#').next().unwrap().split_once(": ").unwrap();
            p.chars.insert(char::from_u32(u32::from_str_radix(&k[2..], 16).unwrap()).unwrap(), v.trim().into());
        }
        for l in simple.lines() {
            let (a, b) = l.split_once('\t').unwrap();
            p.simplified.insert(a.chars().next().unwrap(), b.chars().next().unwrap());
        }
        p.merged.extend(['发', '个']);
        p
    }

    /// The readings the first version got wrong (it read 音樂 as yīn lè and
    /// 銀行 as yín xíng), in both ways of writing.
    #[test]
    fn chinese_is_read_by_the_phrase() {
        let p = small();
        for (line, want) in [
            ("音樂", "yīn yuè"), ("音乐", "yīn yuè"), ("快樂的人", "kuài lè de rén"), ("銀行", "yín háng"), ("覺得", "jué de"), ("觉得", "jué de"),
            ("睡覺", "shuì jiào"), ("重新", "chóng xīn"), ("長大了", "zhǎng dà le"), ("了無新意", "liǎo wú xīn yì"), ("是不是最", "shì bú shì zuì"),
            ("我得走了", "wǒ děi zǒu le"), ("跑得快", "pǎo de kuài"), ("路很長", "lù hěn cháng"), ("慢慢地走", "màn màn de zǒu"), ("慢慢地下", "màn màn de xià"), ("地下", "dì xià"), ("一個人", "yí gè rén"),
            // Both become 发 when simplified; each keeps its own reading.
            ("髮", "fà"), ("發", "fā"), ("髮端", "fà duān"), ("發端", "fā duān"), ("無處", "wú chù"),
            // 一 and 不 as they are said, not as they are listed.
            ("不走", "bù zǒu"), ("不要", "bú yào"), ("一人", "yì rén"), ("一路", "yí lù"), ("唯一", "wéi yī"), ("唯一的路", "wéi yī de lù"),
            ("重來", "chóng lái"), ("沈重", "chén zhòng"), ("睡著了", "shuì zháo le"), ("這個", "zhè ge"),
            ("得到", "dé dào"), ("看得到", "kàn de dào"), ("不就得了", "bú jiù dé le"),
            ("Oh 音樂，快樂！", "Oh yīn yuè, kuài lè!"), ("音樂 love", "yīn yuè love"),
        ] {
            assert_eq!(spell_out(&p.read(line)), want, "{line}");
        }
        // Nothing is lost on the way: the pieces are the line.
        let line = "Hey 我得走了，bye～";
        assert_eq!(p.read(line).iter().map(|r| r.text.as_str()).collect::<String>(), line);
    }

    #[test]
    fn every_language_has_a_name_and_a_plan() {
        for (code, name) in LANGUAGES {
            assert!(!name.is_empty() && code.len() >= 2);
        }
        assert_eq!((name("ja"), name("zh"), name("he")), ("Japanese", "Chinese", "Hebrew"));
        assert_eq!(reader("en"), Reader::NotNeeded);
        assert_eq!(reader("th"), Reader::None);
        assert!(same("zh", "zh-TW") && same("he", "iw") && !same("ja", "en"));
    }
}

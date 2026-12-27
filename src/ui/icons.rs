//! Fonts: the interface's (Inter), and the icons (Material Symbols, two
//! styles). They are part of the program, so it looks the same everywhere.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use iced::font::{Family, Weight};
use iced::widget::{text, Text};
use iced::Font;

pub const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../assets/fonts/PlayerIcons.ttf"),
    include_bytes!("../../assets/fonts/PlayerIconsFilled.ttf"),
];

pub const OUTLINE: Font = Font::with_name("Player Icons");
const FILLED: Font = Font::with_name("Player Icons Filled");

/// An outlined icon.
pub fn icon<'a>(glyph: char, size: f32) -> Text<'a> {
    text(glyph.to_string()).font(OUTLINE).size(size).line_height(1.0)
}

/// The same icon filled in: active things, and the playback buttons.
pub fn filled<'a>(glyph: char, size: f32) -> Text<'a> {
    icon(glyph, size).font(FILLED)
}

// ── Text ──────────────────────────────────────────────────────────────────────

/// A font and the weights it comes in (none: all four).
type Loaded = Mutex<(&'static str, Vec<u16>)>;

static UI_FONT: Loaded = Mutex::new(("Inter", Vec::new()));
static LYRICS_FONT: Loaded = Mutex::new(("Inter", Vec::new()));

/// Uses other installed fonts for the interface and the lyrics.
pub fn set_fonts(ui: &str, lyrics: &str) {
    set_font(&UI_FONT, ui);
    set_font(&LYRICS_FONT, if lyrics.is_empty() { ui } else { lyrics });
}

fn set_font(which: &Loaded, name: &str) {
    let mut font = which.lock().unwrap();
    if font.0 != name {
        let weights = if name == "Inter" { Vec::new() } else { weights_of(name) };
        // iced wants names that live forever; this one changes a handful of
        // times in the life of the program.
        *font = (Box::leak(name.to_string().into_boxed_str()), weights);
    }
}

fn weights_of(family: &str) -> Vec<u16> {
    let mut fonts = iced::advanced::graphics::text::font_system().write().unwrap();
    fonts.raw().db().faces().filter(|f| f.families.iter().any(|(name, _)| name == family)).map(|f| f.weight.0).collect()
}

/// The interface's font. Text in a weight that the font lacks would be drawn
/// in some other font, so it gets the nearest one there is.
pub fn ui(weight: Weight) -> Font {
    in_weight(&UI_FONT, weight)
}

fn in_weight(which: &Loaded, weight: Weight) -> Font {
    let font = which.lock().unwrap();
    Font { family: Family::Name(font.0), weight: nearest(weight, &font.1), ..Font::DEFAULT }
}

/// The font for lyrics in a language: the chosen one, unless the language
/// has its own shapes.
pub fn lyrics(lang: &str, weight: Weight) -> Font {
    let own = in_weight(&LYRICS_FONT, weight);
    let has_all = matches!(own.family, Family::Name(name) if name.contains("CJK"));
    if has_all || !matches!(lang, "ja" | "ko" | "zh") { own } else { cjk(lang, weight) }
}

fn nearest(weight: Weight, have: &[u16]) -> Weight {
    const ALL: [(u16, Weight); 9] = [
        (100, Weight::Thin),
        (200, Weight::ExtraLight),
        (300, Weight::Light),
        (400, Weight::Normal),
        (500, Weight::Medium),
        (600, Weight::Semibold),
        (700, Weight::Bold),
        (800, Weight::ExtraBold),
        (900, Weight::Black),
    ];
    let want = ALL.iter().find(|(_, w)| *w == weight).map_or(400, |(n, _)| *n);
    let found = have.iter().min_by_key(|n| n.abs_diff(want));
    ALL.iter().find(|(n, _)| Some(n) == found).map_or(weight, |(_, w)| *w)
}

/// Which region's shapes kanji/hanzi take when the text alone doesn't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Han {
    Japanese,
    Chinese,
}

static HAN: AtomicU8 = AtomicU8::new(0);

pub fn set_default_han(han: Han) {
    HAN.store(han as u8, Ordering::Relaxed);
}

/// The interface font for `s`, or for Chinese, Japanese and Korean the Noto
/// font with that language's own shapes (the same character is drawn
/// differently in each, and the automatic choice is Chinese for all).
pub fn font_for(s: &str, weight: Weight) -> Font {
    let base = ui(weight);
    if s.is_ascii() || matches!(base.family, Family::Name(name) if name.contains("CJK")) {
        return base;
    }
    let (mut han, mut noto) = (false, false);
    for c in s.chars() {
        match c {
            '\u{3040}'..='\u{30ff}' => return cjk("ja", weight),
            '\u{ac00}'..='\u{d7a3}' => return cjk("ko", weight),
            '\u{3400}'..='\u{9fff}' => han = true,
            // Hebrew, Arabic, Hindi, Thai…: the system's Noto fonts step in,
            // which have no semibold.
            '\u{590}'..='\u{1cff}' => noto = true,
            _ => {}
        }
    }
    match (han, HAN.load(Ordering::Relaxed)) {
        (false, _) if noto && weight == Weight::Semibold => ui(Weight::Bold),
        (false, _) => base,
        (true, 1) => cjk("zh", weight),
        (true, _) => cjk("ja", weight),
    }
}

/// The font for text in a known language.
pub fn cjk(lang: &str, weight: Weight) -> Font {
    let name = match lang {
        "ja" => "Noto Sans CJK JP",
        "ko" => "Noto Sans CJK KR",
        "zh" => "Noto Sans CJK SC",
        _ => return ui(weight),
    };
    // The family has no semibold.
    let weight = if weight == Weight::Semibold { Weight::Bold } else { weight };
    Font { family: Family::Name(name), weight, ..Font::DEFAULT }
}

pub const HOME: char = '\u{e9b2}';
pub const LIBRARY_MUSIC: char = '\u{e030}';
pub const ARTIST: char = '\u{e01a}';
pub const ALBUM: char = '\u{e019}';
pub const GENRES: char = '\u{e6ee}';
pub const FAVORITE: char = '\u{e87e}';
pub const HISTORY: char = '\u{e8b3}';
pub const TRENDING_UP: char = '\u{e8e5}';
pub const QUEUE_MUSIC: char = '\u{e03d}';
pub const LYRICS: char = '\u{ec0b}';
pub const SEARCH: char = '\u{e8b6}';
pub const SETTINGS: char = '\u{e8b8}';
pub const PLAY_ARROW: char = '\u{e037}';
pub const PAUSE: char = '\u{e034}';
pub const SKIP_NEXT: char = '\u{e044}';
pub const SKIP_PREVIOUS: char = '\u{e045}';
pub const SHUFFLE: char = '\u{e043}';
pub const REPEAT: char = '\u{e040}';
pub const REPEAT_ONE: char = '\u{e041}';
pub const VOLUME_UP: char = '\u{e050}';
pub const VOLUME_DOWN: char = '\u{e04d}';
pub const VOLUME_OFF: char = '\u{e04f}';
pub const SMART_DISPLAY: char = '\u{f06a}';
pub const MUSIC_NOTE: char = '\u{e405}';
pub const FULLSCREEN: char = '\u{e5d0}';
pub const FULLSCREEN_EXIT: char = '\u{e5d1}';
pub const CLOSE: char = '\u{e5cd}';
pub const ADD: char = '\u{e145}';
pub const DELETE: char = '\u{e92e}';
pub const EDIT: char = '\u{f097}';
pub const MORE_VERT: char = '\u{e5d4}';
pub const MORE_HORIZ: char = '\u{e5d3}';
pub const KEYBOARD_ARROW_UP: char = '\u{e316}';
pub const KEYBOARD_ARROW_DOWN: char = '\u{e313}';
pub const ARROW_BACK: char = '\u{e5c4}';
pub const ARROW_FORWARD: char = '\u{e5c8}';
pub const DOWNLOAD: char = '\u{f090}';
pub const UPLOAD: char = '\u{f09b}';
pub const PLAYLIST_ADD: char = '\u{e03b}';
pub const PLAYLIST_PLAY: char = '\u{e05f}';
pub const FOLDER_OPEN: char = '\u{e2c8}';
pub const CHECK: char = '\u{e5ca}';
pub const CHECK_CIRCLE: char = '\u{f0be}';
pub const TUNE: char = '\u{e429}';
pub const KEYBOARD: char = '\u{e312}';
pub const REFRESH: char = '\u{e5d5}';
pub const VISIBILITY: char = '\u{e8f4}';
pub const VISIBILITY_OFF: char = '\u{e8f5}';
pub const LINK: char = '\u{e250}';
pub const OPEN_IN_NEW: char = '\u{e89e}';
pub const OPEN_IN_FULL: char = '\u{f1ce}';
pub const PICTURE_IN_PICTURE_ALT: char = '\u{e911}';
pub const KEEP: char = '\u{f026}';
pub const SMART_TOY: char = '\u{f06c}';
pub const GRAPHIC_EQ: char = '\u{e1b8}';
pub const IMAGE: char = '\u{e3f4}';
pub const ERROR: char = '\u{f8b6}';
pub const REMOVE: char = '\u{e15b}';
pub const MENU: char = '\u{e5d2}';
pub const ARROW_UPWARD: char = '\u{e5d8}';
pub const ARROW_DOWNWARD: char = '\u{e5db}';
pub const SPEAKER: char = '\u{e32d}';
pub const INSIGHTS: char = '\u{f092}';
pub const BLOCK: char = '\u{f08c}';
pub const SAVE: char = '\u{e161}';
pub const CONTENT_COPY: char = '\u{e14d}';
pub const SCHEDULE: char = '\u{efd6}';

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_a_font_lacks_become_the_nearest_it_has() {
        let two = [400, 700];
        assert_eq!([Weight::Normal, Weight::Medium, Weight::Semibold, Weight::Bold].map(|w| nearest(w, &two)), [Weight::Normal, Weight::Normal, Weight::Bold, Weight::Bold]);
        assert_eq!(nearest(Weight::Semibold, &[400]), Weight::Normal);
        assert_eq!(nearest(Weight::Semibold, &[]), Weight::Semibold);
    }
}

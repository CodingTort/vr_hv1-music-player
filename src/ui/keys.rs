//! What the keys do, and how that is changed.

use std::collections::BTreeMap;

use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};

/// What can be done by key: its name in the settings file, the usual keys
/// (the first one is shown), and what it is for people.
pub const ACTIONS: [(&str, &[&str], &str); 42] = [
    ("play", &["space"], "Play or pause"),
    ("next", &["n"], "Next song"),
    ("previous", &["p"], "Previous song"),
    ("back", &["left"], "Back a few seconds"),
    ("forward", &["right"], "Forward a few seconds"),
    ("louder", &["+", "="], "Louder"),
    ("quieter", &["-"], "Quieter"),
    ("mute", &["m"], "Mute"),
    ("shuffle", &["s"], "Shuffle"),
    ("repeat", &["r"], "Repeat"),
    ("like", &["l", "f"], "Like the playing song"),
    ("now_playing", &["t"], "Now playing"),
    ("video", &["v"], "Song or video"),
    ("fullscreen", &["f11"], "Full screen"),
    ("mini", &["i"], "Mini player"),
    ("lyrics", &["k"], "Lyrics"),
    ("queue", &["u"], "Up next"),
    ("sound", &["o"], "Output, equaliser and sleep timer"),
    ("visualizer", &["b"], "Visualiser"),
    ("translation", &["g"], "Translate the lyrics"),
    ("pronunciation", &["j"], "Show how the lyrics are said"),
    ("lyrics_sooner", &["["], "Lyrics sooner"),
    ("lyrics_later", &["]"], "Lyrics later"),
    ("search", &["/", "ctrl+f"], "Search"),
    ("add_music", &["y"], "Add music from YouTube"),
    ("add_to_playlist", &["a"], "Add to a playlist"),
    ("new_playlist", &["c"], "New playlist"),
    ("edit", &["e"], "Edit details"),
    ("delete", &["delete"], "Delete the chosen songs"),
    ("select_all", &["ctrl+a"], "Choose all songs"),
    ("up", &["up"], "Choose the song above"),
    ("down", &["down"], "Choose the song below"),
    ("play_chosen", &["enter"], "Play the chosen song"),
    ("page_back", &["alt+left"], "Page back"),
    ("page_forward", &["alt+right"], "Page forward"),
    ("home", &["ctrl+1"], "Home"),
    ("songs", &["ctrl+2"], "All songs"),
    ("sidebar", &["ctrl+b"], "Sidebar: full, icons or hidden"),
    ("rescan", &["f5"], "Look for new songs"),
    ("shortcuts", &["?", "ctrl+k"], "These shortcuts"),
    ("settings", &["ctrl+,"], "Settings"),
    ("quit", &["ctrl+q"], "Quit"),
];

/// The key that counts: with what Shift and AltGr make of it ("?", "["), and
/// on keyboards without Latin letters the one in the same place.
pub fn typed(key: Key, place: Physical) -> Key {
    key.to_latin(place).map_or(key, |c| Key::Character(c.to_string().into()))
}

/// A key press as it is written in the settings, like "ctrl+right".
pub fn name(key: &Key, mods: Modifiers) -> Option<String> {
    let base = match key.as_ref() {
        Key::Character(c) => c.to_lowercase(),
        Key::Named(n) => match n {
            Named::Space => "space",
            Named::ArrowLeft => "left",
            Named::ArrowRight => "right",
            Named::ArrowUp => "up",
            Named::ArrowDown => "down",
            Named::Enter => "enter",
            Named::Delete => "delete",
            Named::Backspace => "backspace",
            Named::Home => "home",
            Named::End => "end",
            Named::PageUp => "pageup",
            Named::PageDown => "pagedown",
            Named::Insert => "insert",
            Named::Tab => "tab",
            Named::F1 => "f1",
            Named::F2 => "f2",
            Named::F3 => "f3",
            Named::F4 => "f4",
            Named::F5 => "f5",
            Named::F6 => "f6",
            Named::F7 => "f7",
            Named::F8 => "f8",
            Named::F9 => "f9",
            Named::F10 => "f10",
            Named::F11 => "f11",
            Named::F12 => "f12",
            _ => return None,
        }
        .to_string(),
        Key::Unidentified => return None,
    };
    let mut name = String::new();
    // Windows says Ctrl and Alt for AltGr, which is how "[" is typed on
    // many keyboards.
    let types = mods.control() && mods.alt() && matches!(key, Key::Character(_));
    let mods = if types { Modifiers::empty() } else { mods };
    if mods.command() {
        name.push_str("ctrl+");
    }
    if mods.alt() {
        name.push_str("alt+");
    }
    // Shift is part of what a character is ("?"), but not of the arrows.
    if mods.shift() && matches!(key, Key::Named(_)) {
        name.push_str("shift+");
    }
    Some(name + &base)
}

/// For people: "Ctrl + →".
pub fn shown(name: &str) -> String {
    if name.is_empty() {
        return "None".into();
    }
    // ("ctrl++" is Ctrl and the plus key.)
    let (mods, key) = match name.strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None => name.rsplit_once('+').filter(|(_, k)| !k.is_empty()).unwrap_or(("", name)),
    };
    let key = match key {
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "-" => "−".into(),
        k => k[..1].to_uppercase() + &k[1..],
    };
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    mods.split('+').filter(|m| !m.is_empty()).map(|m| if m == "ctrl" { command.into() } else { m[..1].to_uppercase() + &m[1..] }).chain([key]).collect::<Vec<_>>().join(" + ")
}

/// The key for an action: the one chosen, or the usual one.
pub fn key_of<'a>(own: &'a BTreeMap<String, String>, action: &'a str) -> &'a str {
    match own.get(action) {
        Some(key) => key,
        None => ACTIONS.iter().find(|(id, ..)| *id == action).map_or("", |(_, keys, _)| keys.iter().find(|k| !own.values().any(|o| o == *k)).copied().unwrap_or("")),
    }
}

/// What a key does. Chosen keys come first; the usual ones of an action
/// that was given another key do nothing.
pub fn action(own: &BTreeMap<String, String>, key: &str) -> Option<&'static str> {
    let chosen = own.iter().find(|(_, k)| *k == key).map(|(a, _)| a.as_str());
    ACTIONS.iter().find(|(id, keys, _)| chosen.map_or(!own.contains_key(*id) && keys.contains(&key), |c| c == *id)).map(|(id, ..)| *id)
}

/// Gives an action another key. Whatever had it before has none then, and is
/// returned.
pub fn assign(own: &mut BTreeMap<String, String>, to: &'static str, key: String) -> Option<&'static str> {
    let had = action(own, &key).filter(|a| *a != to);
    if let Some(had) = had {
        // One of several usual keys isn't missed.
        if own.contains_key(had) || ACTIONS.iter().any(|(id, keys, _)| *id == had && keys.len() == 1) {
            own.insert(had.into(), String::new());
        }
    }
    own.insert(to.into(), key);
    // Back to the usual one: nothing to remember.
    own.retain(|id, key| !ACTIONS.iter().any(|(a, keys, _)| a == id && keys[0] == key));
    had
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_actions_share_a_usual_key() {
        let mut all: Vec<&str> = ACTIONS.iter().flat_map(|(_, keys, _)| keys.iter().copied()).collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn keys_have_names_and_people_can_read_them() {
        let c = |c: &str| Key::Character(c.into());
        assert_eq!(name(&c("N"), Modifiers::empty()).unwrap(), "n");
        assert_eq!(name(&c("?"), Modifiers::SHIFT).unwrap(), "?");
        assert_eq!(name(&c("+"), Modifiers::COMMAND).unwrap(), "ctrl++");
        assert_eq!(name(&Key::Named(Named::ArrowLeft), Modifiers::ALT | Modifiers::SHIFT).unwrap(), "alt+shift+left");
        assert_eq!(name(&Key::Named(Named::Shift), Modifiers::SHIFT), None);
        for (key, says) in [("ctrl++", "+"), ("+", "+"), ("space", "Space"), ("alt+shift+left", "Alt + Shift + ←"), ("n", "N"), ("", "None"), ("f11", "F11")] {
            assert!(shown(key).ends_with(says), "{key} is {}", shown(key));
        }
    }

    #[test]
    fn every_keyboard_has_the_shortcuts() {
        use iced::keyboard::key::Code;
        let press = |k: &str, place| name(&typed(Key::Character(k.into()), Physical::Code(place)), Modifiers::empty()).unwrap();
        assert_eq!(press("?", Code::Slash), "?");
        assert_eq!(press("K", Code::KeyK), "k");
        // Russian and Greek ones, and a German "ö".
        assert_eq!((press("л", Code::KeyK), press("κ", Code::KeyK), press("ö", Code::Semicolon)), ("k".into(), "k".into(), "ö".into()));
        assert_eq!(typed(Key::Named(Named::ArrowLeft), Physical::Code(Code::ArrowLeft)), Key::Named(Named::ArrowLeft));
    }

    #[test]
    fn another_key_can_be_chosen_and_taken_back() {
        let mut own = BTreeMap::new();
        assert_eq!(action(&own, "f"), Some("like"));
        // N for "like": "next" has no key then.
        assert_eq!(assign(&mut own, "like", "n".into()), Some("next"));
        assert_eq!((action(&own, "n"), action(&own, "l"), key_of(&own, "next"), key_of(&own, "like")), (Some("like"), None, "", "n"));
        assert_eq!(assign(&mut own, "next", "ctrl+right".into()), None);
        assert_eq!(action(&own, "ctrl+right"), Some("next"));
        // Search keeps its other key.
        assert_eq!(assign(&mut own, "mute", "/".into()), Some("search"));
        assert_eq!((action(&own, "ctrl+f"), key_of(&own, "search")), (Some("search"), "ctrl+f"));
        // All as usual again.
        for (id, usual) in [("like", "l"), ("next", "n"), ("mute", "m")] {
            assign(&mut own, id, usual.into());
        }
        assert!(own.is_empty(), "{own:?}");
    }
}

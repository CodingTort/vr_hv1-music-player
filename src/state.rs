use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedState {
    #[serde(serialize_with = "crate::config::tidy_opt_f32", skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    pub show_lyrics: Option<bool>,
    #[serde(serialize_with = "crate::config::tidy_opt_f32", skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    /// The window's size when it was closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<(u32, u32)>,
    /// And that of the small window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mini: Option<(u32, u32)>,
    #[serde(serialize_with = "crate::config::tidy_opt_f32", skip_serializing_if = "Option::is_none")]
    pub lyrics_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyrics_romaji: Option<bool>,
    /// The page that was open, if the player is to start there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

fn state_path() -> PathBuf {
    crate::system::config_dir().join("state.toml")
}

pub fn load() -> SavedState {
    crate::persist::read_file(&state_path(), |text| toml::from_str(text).ok()).unwrap_or_default()
}

/// The romaji switch used to be kept here; it is a setting now.
pub fn migrate() {
    let mut saved = load();
    if saved.lyrics_romaji.take() == Some(true) {
        let mut cfg = crate::config::Config::clone(&crate::config::get());
        cfg.lyrics_pronunciation = true;
        crate::config::set(cfg);
        save(&saved);
    }
}

pub fn save(s: &SavedState) {
    if let Ok(content) = toml::to_string(s) {
        crate::persist::write_later(state_path(), content);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_state_has_no_float_noise() {
        let s = super::SavedState { volume: Some(0.01), show_lyrics: Some(true), ..Default::default() };
        let text = toml::to_string(&s).unwrap();
        assert_eq!(text, "volume = 0.01\nshow_lyrics = true\n");
    }
}

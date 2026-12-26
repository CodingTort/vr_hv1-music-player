use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

/// The settings in use. They can change at any time (`set`), so callers take
/// a snapshot with `get` instead of holding on to one.
static CONFIG: RwLock<Option<Arc<Config>>> = RwLock::new(None);

#[derive(Deserialize, Serialize, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    pub music_dir: String, // String para suportar "~" antes de expandir
    #[serde(serialize_with = "tidy_f32")]
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: bool,
    pub language: String,
    pub seek_step: u64,
    #[serde(serialize_with = "tidy_f32")]
    pub volume_step: f32,
    // YouTube search / download (via yt-dlp)
    pub yt_dlp_path: String,
    pub yt_dlp_format: String,
    pub yt_dlp_quality: String,
    pub yt_dlp_output: String,
    pub yt_search_results: usize,
    // Theme / UI
    pub theme_mode: String, // "auto" | "manual"
    pub theme_preset: String,
    pub use_glassmorphism: bool,
    #[serde(serialize_with = "tidy_f32")]
    pub corner_radius: f32,
    pub background_kind: String,
    pub background_color: String,
    pub background_gradient_from: String,
    pub background_gradient_to: String,
    #[serde(serialize_with = "tidy_f32")]
    pub background_gradient_angle: f32,
    pub background_image: String, // empty = none
    // Lyrics: look up lyrics on lrclib.net when none are found locally
    pub lyrics_online: bool,
    // Look online for albums, genres and artists' pictures
    pub look_up: bool,
    // Spectrum bars: "mirrored" (above and below a centre line) | "bottom"
    pub spectrum_style: String,
    // Album cover size in the player panel, in pixels (focus layout: 1.4×)
    #[serde(serialize_with = "tidy_f32")]
    pub cover_size: f32,
    // Terminal client: port of the phone player page (`o` switches output)
    pub phone_port: u16,
    // Discord bot (YoutubeMusicDiscordBot): its data folder, whose
    // playlist_cache.json is the queue exchanged with playlists here
    pub bot_data_dir: String,

    // Look
    /// "theme", "cover" (follows the playing song) or a #rrggbb colour
    pub accent: String,
    pub ui_font: String,
    /// Size of everything: 1.0 = normal
    #[serde(serialize_with = "tidy_f32")]
    pub ui_scale: f32,
    pub density: String, // "comfortable" | "compact"
    // Layout
    pub sidebar: String,         // "full" | "icons" | "hidden"
    pub player_position: String, // "bottom" | "top"
    pub panel_side: String,      // "right" | "left"
    pub progress_style: String,  // "center" | "edge"
    pub show_visualizer: bool,
    /// Also softly behind the player bar's buttons
    pub visualizer_in_bar: bool,
    /// Show "Song" by "Artist" instead of a YouTube title and channel name
    pub clean_titles: bool,
    pub home_sections: Vec<String>,
    pub notifications: bool,
    // Lyrics
    #[serde(serialize_with = "tidy_f32")]
    pub lyrics_size: f32,
    pub lyrics_align: String, // "left" | "center"
    /// Readings over the characters
    pub lyrics_furigana: bool,
    pub lyrics_pinyin_above: bool,
    /// How the line is pronounced, in Latin letters, below it
    pub lyrics_pronunciation: bool,
    pub lyrics_translation: bool,
    pub translate_to: String, // "auto" (the system's language) or a code such as "en"
    // Video
    /// Tallest picture to stream (1080 = 1080p); 0 picks one to fit the window
    pub video_quality: u32,
    pub video_hardware: bool,
    /// Milliseconds to hold the picture back, for Bluetooth headphones
    pub video_delay_ms: i32,
}

/// Every part of the Home page, in its default order.
pub const HOME_SECTIONS: [&str; 5] = ["recent", "most_played", "liked", "artists", "albums"];

impl Default for Config {
    fn default() -> Self {
        Config {
            music_dir: "~/Music".into(),
            volume: 0.8,
            shuffle: false,
            repeat: false,
            language: "auto".into(),
            seek_step: 5,
            volume_step: 0.05,
            yt_dlp_path: "yt-dlp".into(),
            yt_dlp_format: "mp3".into(),
            yt_dlp_quality: "128K".into(),
            yt_dlp_output: "%(title)s.%(ext)s".into(),
            yt_search_results: 15,
            theme_mode: "auto".into(),
            theme_preset: "midnight".into(),
            use_glassmorphism: true,
            corner_radius: 10.0,
            background_kind: "none".into(),
            background_color: "#11111b".into(),
            background_gradient_from: "#1e1b2e".into(),
            background_gradient_to: "#0f0e17".into(),
            background_gradient_angle: 135.0,
            background_image: String::new(),
            lyrics_online: true,
            look_up: true,
            spectrum_style: "mirrored".into(),
            cover_size: 240.0,
            phone_port: 8337,
            bot_data_dir: crate::bot_exchange::DEFAULT_DIR.into(),
            accent: "theme".into(),
            ui_font: "Inter".into(),
            ui_scale: 1.0,
            density: "comfortable".into(),
            sidebar: "full".into(),
            player_position: "bottom".into(),
            panel_side: "right".into(),
            progress_style: "center".into(),
            show_visualizer: true,
            visualizer_in_bar: false,
            clean_titles: true,
            home_sections: HOME_SECTIONS.map(String::from).to_vec(),
            notifications: true,
            lyrics_size: 22.0,
            lyrics_align: "left".into(),
            lyrics_furigana: true,
            lyrics_pinyin_above: false,
            lyrics_pronunciation: false,
            lyrics_translation: false,
            translate_to: "auto".into(),
            video_quality: 0,
            video_hardware: false,
            video_delay_ms: 0,
        }
    }
}

impl Config {
    /// Retorna `music_dir` com `~` expandido para `$HOME`.
    pub fn music_path(&self) -> PathBuf {
        expand_tilde(&self.music_dir)
    }
}

// ── Inicialização ─────────────────────────────────────────────────────────────

pub fn load() {
    get();
}

pub fn get() -> Arc<Config> {
    if let Some(cfg) = CONFIG.read().unwrap().as_ref() {
        return cfg.clone();
    }
    CONFIG.write().unwrap().get_or_insert_with(|| Arc::new(read_or_default())).clone()
}

/// Puts new settings into use at once, everywhere, and saves them.
pub fn set(cfg: Config) {
    if let Ok(text) = toml::to_string_pretty(&cfg) {
        crate::persist::write_later(config_path(), text);
    }
    *CONFIG.write().unwrap() = Some(Arc::new(cfg));
}

fn read_or_default() -> Config {
    let path = config_path();

    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let cfg = Config::default();
        std::fs::write(&path, toml::to_string_pretty(&cfg).unwrap_or_default()).ok();
        eprintln!("lavanda: settings created in {}", path.display());
        return cfg;
    }

    let content = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("lavanda: could not read the settings: {e}");
            return Config::default();
        }
    };

    match toml::from_str::<Config>(&content) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("lavanda: the settings file has a mistake ({e}); using the defaults");
            Config::default()
        }
    }
}

/// f32 settings saved as written (0.8, not 0.800000011920929): the value
/// is widened to f64 and rounded to six decimals.
pub fn tidy(v: f32) -> f64 {
    (v as f64 * 1e6).round() / 1e6
}

pub fn tidy_f32<S: serde::Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(tidy(*v))
}

pub fn tidy_opt_f32<S: serde::Serializer>(v: &Option<f32>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => s.serialize_some(&tidy(*v)),
        None => s.serialize_none(),
    }
}

pub fn config_path() -> PathBuf {
    expand_tilde("~/.config/lavanda/config.toml")
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if path.starts_with("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(&path[2..])
    } else {
        PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_numbers_have_no_float_noise() {
        let mut cfg = super::Config::default();
        cfg.volume = 0.01;
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(text.contains("volume = 0.01\n"), "{text}");
        assert!(text.contains("volume_step = 0.05\n"), "{text}");
        let back: super::Config = toml::from_str(&text).unwrap();
        assert_eq!(back.volume, 0.01);
    }

    #[test]
    fn settings_files_from_older_versions_still_load() {
        let old = "music_dir = \"~/Music\"\ntheme_mode = \"manual\"\ntheme_preset = \"rose pine\"\ncorner_radius = 20.0\n";
        let cfg: super::Config = toml::from_str(old).unwrap();
        assert_eq!((cfg.theme_preset.as_str(), cfg.corner_radius), ("rose pine", 20.0));
        // Everything new has its default.
        assert_eq!((cfg.sidebar.as_str(), cfg.video_quality, cfg.lyrics_translation), ("full", 0, false));
    }
}

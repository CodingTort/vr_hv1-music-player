use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

/// The settings in use. They can change at any time (`set`), so callers take
/// a snapshot with `get` instead of holding on to one.
static CONFIG: RwLock<Option<Arc<Config>>> = RwLock::new(None);

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    pub music_dir: String, // String para suportar "~" antes de expandir
    #[serde(serialize_with = "tidy_f32")]
    pub volume: f32,
    pub shuffle: bool,
    /// "fair" (artists apart, what was heard lately comes later) | "random"
    pub shuffle_style: String,
    pub repeat: bool,
    /// Carry on with the queue and the moment it was closed at
    pub carry_on: bool,
    /// Write down what was listened to and when, for "Your listening"
    pub keep_history: bool,
    /// When the queue is over: "stop", or "more" for songs that go with it
    pub when_over: String,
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
    // The player on a phone, in its browser: its port, whether the desktop
    // app serves it, and whether it can be reached in the home network too
    // (else only through Tailscale)
    pub phone_port: u16,
    pub phone: bool,
    pub phone_wifi: bool,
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
    /// The small window stays above the others.
    pub mini_on_top: bool,
    /// Closing the window leaves the music on.
    pub close_hides: bool,
    pub show_visualizer: bool,
    /// Also softly behind the player bar's buttons
    pub visualizer_in_bar: bool,
    /// Show "Song" by "Artist" instead of a YouTube title and channel name
    pub clean_titles: bool,
    pub home_sections: Vec<String>,
    /// Songs from YouTube on the home page that go with the ones played most.
    pub discover: bool,
    /// Mixes of the listener's own songs, on the Home page.
    pub mixes: bool,
    pub notifications: bool,
    /// Ask GitHub once a day whether there is a newer version.
    pub updates: bool,
    /// Show the playing song on the listener's Discord profile, with the ID
    /// of an application they made there.
    pub discord: bool,
    pub discord_app: String,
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
    // Sound
    /// Seconds for which two songs overlap; 0 joins them without a gap
    #[serde(serialize_with = "tidy_f32")]
    pub crossfade: f32,
    /// Play every song equally loud: "off", "quiet", "normal" or "loud"
    pub loudness: String,
    pub equalizer: bool,
    /// dB for 31, 62, 125, 250, 500 Hz, 1, 2, 4, 8 and 16 kHz
    #[serde(serialize_with = "tidy_list")]
    pub equalizer_bands: Vec<f32>,
    /// Faster or slower, and higher or lower with it
    #[serde(serialize_with = "tidy_f32")]
    pub speed: f32,
    /// The sound output; empty = the system's usual one
    pub output: String,
    // Your own theme ("own" as theme_preset)
    pub own_base: String,
    pub own_panels: String,
    pub own_text: String,
    pub own_accent: String,
    /// How dark the background picture is made; 0 = only as much as reading needs
    #[serde(serialize_with = "tidy_f32")]
    pub background_dim: f32,
    /// The blurred cover flows slowly on the Now Playing page.
    pub background_moves: bool,
    // More of the look
    /// Parts glide to their new place instead of jumping there
    pub animations: bool,
    /// On the Now Playing page: "corners", "circle" or "record" (it turns)
    pub cover_shape: String,
    /// "accent" | "rainbow"
    pub spectrum_colors: String,
    /// The buttons on the right of the player bar
    pub bar_buttons: Vec<String>,
    pub sidebar_items: Vec<String>,
    /// How wide the covers on Home, Artists, Albums and Genres are, at least
    #[serde(serialize_with = "tidy_f32")]
    pub card_size: f32,
    /// Instead of "Good evening"
    pub greeting: String,
    /// What is open after the start: "home", "songs", "liked" or "last"
    pub start_page: String,
    /// One click plays a song (else two)
    pub click_plays: bool,
    /// Font of lyrics in Latin letters and the like; empty = the interface's
    pub lyrics_font: String,
    pub lyrics_weight: String, // "bold" | "medium" | "normal"
    pub lyrics_color: String,  // empty = goes with the theme and the cover
    /// Keys that were changed, like next = "ctrl+right" ("" = none)
    pub shortcuts: BTreeMap<String, String>,
}

/// Every part of the Home page, in its default order.
pub const HOME_SECTIONS: [&str; 5] = ["recent", "most_played", "liked", "artists", "albums"];
/// And of the sidebar and the player bar.
pub const SIDEBAR_ITEMS: [&str; 9] = ["home", "songs", "artists", "albums", "genres", "liked", "recent", "most_played", "listening"];
pub const BAR_BUTTONS: [&str; 5] = ["video", "lyrics", "queue", "sound", "mini"];

impl Default for Config {
    fn default() -> Self {
        Config {
            music_dir: if cfg!(windows) { crate::system::home().join("Music").display().to_string() } else { "~/Music".into() },
            volume: 0.8,
            shuffle: false,
            shuffle_style: "fair".into(),
            repeat: false,
            carry_on: true,
            keep_history: true,
            when_over: "stop".into(),
            language: "auto".into(),
            seek_step: 5,
            volume_step: 0.05,
            yt_dlp_path: "yt-dlp".into(),
            yt_dlp_format: "m4a".into(),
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
            phone: false,
            phone_wifi: false,
            bot_data_dir: crate::bot_exchange::DEFAULT_DIR.into(),
            accent: "theme".into(),
            ui_font: "Inter".into(),
            ui_scale: 1.0,
            density: "comfortable".into(),
            sidebar: "full".into(),
            player_position: "bottom".into(),
            panel_side: "right".into(),
            progress_style: "center".into(),
            mini_on_top: true,
            close_hides: false,
            show_visualizer: true,
            visualizer_in_bar: false,
            clean_titles: true,
            home_sections: HOME_SECTIONS.map(String::from).to_vec(),
            discover: true,
            mixes: true,
            notifications: true,
            updates: true,
            discord: false,
            discord_app: String::new(),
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
            crossfade: 0.0,
            loudness: "off".into(),
            equalizer: false,
            equalizer_bands: vec![0.0; crate::audio::dsp::BANDS],
            speed: 1.0,
            output: String::new(),
            own_base: String::new(),
            own_panels: String::new(),
            own_text: String::new(),
            own_accent: String::new(),
            background_dim: 0.0,
            background_moves: false,
            animations: true,
            cover_shape: "corners".into(),
            spectrum_colors: "accent".into(),
            bar_buttons: BAR_BUTTONS.map(String::from).to_vec(),
            sidebar_items: SIDEBAR_ITEMS.map(String::from).to_vec(),
            card_size: 150.0,
            greeting: String::new(),
            start_page: "home".into(),
            click_plays: false,
            lyrics_font: String::new(),
            lyrics_weight: "bold".into(),
            lyrics_color: String::new(),
            shortcuts: BTreeMap::new(),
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

/// The settings as this program last read or saved them.
static SAVED: std::sync::Mutex<Option<toml::Table>> = std::sync::Mutex::new(None);

pub fn load() {
    *SAVED.lock().unwrap() = toml::Table::try_from(&*get()).ok();
}

/// What to save: the settings changed here, and the others as the file has
/// them. The other program or a text editor may have changed those meanwhile.
pub fn merged(text: String) -> String {
    let Ok(now) = text.parse::<toml::Table>() else { return text };
    let before = SAVED.lock().unwrap().replace(now.clone());
    let there = std::fs::read_to_string(config_path()).ok().and_then(|t| t.parse().ok());
    before.zip(there).and_then(|(before, there)| join(&before, now, there)).unwrap_or(text)
}

fn join(before: &toml::Table, now: toml::Table, mut there: toml::Table) -> Option<String> {
    for (key, value) in now {
        if before.get(&key) != Some(&value) || !there.contains_key(&key) {
            there.insert(key, value);
        }
    }
    toml::to_string_pretty(&there.try_into::<Config>().ok()?).ok()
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

    crate::persist::read_file(&path, |text| toml::from_str(text).ok()).unwrap_or_default()
}

/// f32 settings saved as written (0.8, not 0.800000011920929): the value
/// is widened to f64 and rounded to six decimals.
pub fn tidy(v: f32) -> f64 {
    (v as f64 * 1e6).round() / 1e6
}

pub fn tidy_f32<S: serde::Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(tidy(*v))
}

fn tidy_list<S: serde::Serializer>(v: &[f32], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(v.iter().map(|v| tidy(*v)))
}

pub fn tidy_opt_f32<S: serde::Serializer>(v: &Option<f32>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => s.serialize_some(&tidy(*v)),
        None => s.serialize_none(),
    }
}

pub fn config_path() -> PathBuf {
    // (It has always been there, whatever $XDG_CONFIG_HOME says.)
    let usual = expand_tilde("~/.config/lavanda/config.toml");
    if usual.exists() { usual } else { crate::system::config_dir().join("config.toml") }
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if path.starts_with("~/") {
        crate::system::home().join(&path[2..])
    } else {
        PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saving_keeps_what_others_changed_in_the_file() {
        let table = |c: &super::Config| toml::Table::try_from(c).unwrap();
        let before = super::Config::default();
        // Here the volume was changed, elsewhere the theme and the speed.
        let mut now = before.clone();
        now.volume = 0.3;
        let mut there = before.clone();
        (there.theme_preset, there.speed) = ("paper".into(), 1.5);
        let mut file = table(&there);
        file.remove("greeting");
        let saved: super::Config = toml::from_str(&super::join(&table(&before), table(&now), file).unwrap()).unwrap();
        assert_eq!((saved.volume, saved.theme_preset.as_str(), saved.speed), (0.3, "paper", 1.5));
        assert!(saved.greeting == before.greeting);
    }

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

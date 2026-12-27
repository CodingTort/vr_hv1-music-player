//! "Revert to default" on the settings page.

use crate::config::Config;

/// Settings that belong together, as on the cards of the settings page, to be
/// put back to their defaults together. (The music folder isn't in any: the
/// library would seem to be gone.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Theme,
    OwnTheme,
    Background,
    Shape,
    /// And the widths of the panels (`state.rs`).
    Window,
    /// What it does rather than how it looks.
    Habits,
    Sidebar,
    Buttons,
    Player,
    /// And the lists' columns (`persist.rs`).
    Lists,
    Home,
    Lyrics,
    LyricsLook,
    LyricsExtras,
    Keys,
    Video,
    Library,
    Downloads,
    Playback,
    Sound,
    Equalizer,
    Phone,
    Bot,
    Discord,
    About,
}

impl Part {
    /// Copies this part's settings, and no others.
    pub fn copy(self, from: &Config, to: &mut Config) {
        macro_rules! copy {
            ($($field:ident),*) => {{ $(to.$field.clone_from(&from.$field);)* }};
        }
        match self {
            Part::Theme => {
                copy!(theme_mode, theme_preset, accent);
                Part::OwnTheme.copy(from, to);
            }
            Part::OwnTheme => copy!(own_base, own_panels, own_text, own_accent),
            Part::Background => {
                copy!(background_kind, background_color, background_gradient_from, background_gradient_to, background_gradient_angle, background_image, background_dim, background_moves, use_glassmorphism)
            }
            Part::Shape => copy!(ui_font, ui_scale, corner_radius, density),
            Part::Window => copy!(sidebar, player_position, progress_style, panel_side, animations),
            Part::Habits => copy!(mini_on_top, close_hides, start_page),
            Part::Sidebar => copy!(sidebar_items),
            Part::Buttons => copy!(bar_buttons),
            Part::Player => copy!(show_visualizer, visualizer_in_bar, spectrum_style, spectrum_colors, cover_shape, cover_size),
            Part::Lists => copy!(clean_titles, click_plays),
            Part::Home => copy!(home_sections, card_size, greeting, discover, mixes),
            Part::Lyrics => copy!(lyrics_online),
            Part::LyricsLook => copy!(lyrics_size, lyrics_align, lyrics_font, lyrics_weight, lyrics_color),
            Part::Keys => copy!(shortcuts),
            Part::LyricsExtras => copy!(lyrics_translation, translate_to, lyrics_pronunciation, lyrics_furigana, lyrics_pinyin_above),
            Part::Video => copy!(video_quality, video_hardware, video_delay_ms),
            Part::Library => copy!(look_up),
            Part::Downloads => copy!(yt_dlp_format, yt_dlp_quality),
            Part::Playback => copy!(seek_step, notifications, shuffle_style, carry_on, keep_history, when_over),
            Part::Sound => copy!(crossfade, loudness, speed, output),
            Part::Equalizer => copy!(equalizer, equalizer_bands),
            Part::Phone => copy!(phone, phone_wifi),
            Part::Bot => copy!(bot_data_dir),
            Part::Discord => copy!(discord, discord_app),
            Part::About => copy!(updates),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Part::*};

    #[test]
    fn each_part_of_the_settings_is_reverted_on_its_own() {
        // Nothing here has its default.
        let changed = Config {
            music_dir: "/songs".into(),
            volume: 0.3,
            shuffle: true,
            shuffle_style: "random".into(),
            repeat: true,
            carry_on: false,
            keep_history: false,
            when_over: "more".into(),
            language: "de".into(),
            seek_step: 30,
            volume_step: 0.1,
            yt_dlp_path: "/bin/yt-dlp".into(),
            yt_dlp_format: "opus".into(),
            yt_dlp_quality: "0".into(),
            yt_dlp_output: "x".into(),
            yt_search_results: 3,
            theme_mode: "manual".into(),
            theme_preset: "rose pine".into(),
            use_glassmorphism: false,
            corner_radius: 22.0,
            background_kind: "image".into(),
            background_color: "#123456".into(),
            background_gradient_from: "#123456".into(),
            background_gradient_to: "#123456".into(),
            background_gradient_angle: 10.0,
            background_image: "/a.png".into(),
            lyrics_online: false,
            look_up: false,
            spectrum_style: "bottom".into(),
            cover_size: 460.0,
            phone_port: 1,
            phone: true,
            phone_wifi: true,
            bot_data_dir: "/bot".into(),
            accent: "cover".into(),
            ui_font: "Serif".into(),
            ui_scale: 1.5,
            density: "compact".into(),
            sidebar: "icons".into(),
            player_position: "top".into(),
            panel_side: "left".into(),
            progress_style: "edge".into(),
            mini_on_top: false,
            close_hides: true,
            show_visualizer: false,
            visualizer_in_bar: true,
            clean_titles: false,
            home_sections: Vec::new(),
            discover: false,
            mixes: false,
            notifications: false,
            updates: false,
            discord: true,
            discord_app: "1".into(),
            lyrics_size: 40.0,
            lyrics_align: "center".into(),
            lyrics_furigana: false,
            lyrics_pinyin_above: true,
            lyrics_pronunciation: true,
            lyrics_translation: true,
            translate_to: "es".into(),
            video_quality: 1080,
            video_hardware: true,
            video_delay_ms: 100,
            crossfade: 6.0,
            loudness: "loud".into(),
            equalizer: true,
            equalizer_bands: vec![1.0; 10],
            speed: 1.25,
            output: "speakers".into(),
            own_base: "#111111".into(),
            own_panels: "#222222".into(),
            own_text: "#eeeeee".into(),
            own_accent: "#00ff00".into(),
            background_dim: 0.5,
            background_moves: true,
            animations: false,
            cover_shape: "record".into(),
            spectrum_colors: "rainbow".into(),
            bar_buttons: Vec::new(),
            sidebar_items: Vec::new(),
            card_size: 200.0,
            greeting: "Hi".into(),
            start_page: "last".into(),
            click_plays: true,
            lyrics_font: "Serif".into(),
            lyrics_weight: "normal".into(),
            lyrics_color: "#ffffff".into(),
            shortcuts: [("next".to_string(), "x".to_string())].into(),
        };
        let table = |c: &Config| toml::Table::try_from(c).unwrap();
        let (before, defaults) = (table(&changed), table(&Config::default()));
        assert!(before.iter().all(|(k, v)| defaults[k] != *v));
        let mut reverted = Vec::new();
        for part in [Theme, Background, Shape, Window, Habits, Sidebar, Buttons, Player, Lists, Home, Lyrics, LyricsLook, LyricsExtras, Keys, Video, Library, Downloads, Playback, Sound, Equalizer, Phone, Bot, Discord, About] {
            let mut cfg = changed.clone();
            part.copy(&Config::default(), &mut cfg);
            for (key, value) in table(&cfg) {
                if value != before[&key] {
                    assert_eq!(value, defaults[&key]);
                    reverted.push(key);
                }
            }
            // Taking it back restores everything.
            part.copy(&changed, &mut cfg);
            assert!(cfg == changed);
        }
        // Each setting in one part only, and all that the settings page shows.
        let mut left: Vec<&String> = before.keys().filter(|k| !reverted.contains(k)).collect();
        left.sort();
        assert_eq!(left, ["language", "music_dir", "phone_port", "repeat", "shuffle", "volume", "volume_step", "yt_dlp_output", "yt_dlp_path", "yt_search_results"]);
        assert_eq!(reverted.len() + left.len(), before.len());
    }
}

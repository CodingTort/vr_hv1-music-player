//! Ready-made looks: many settings changed by one press. And looks as text,
//! to send to somebody.

use serde_json::{Map, Value};

use crate::config::Config;
use crate::defaults::Part;

/// What makes up a look.
pub const PARTS: &[Part] = &[Part::Theme, Part::Background, Part::Shape, Part::Window, Part::Player, Part::Buttons, Part::LyricsLook];

pub struct Look {
    pub name: &'static str,
    pub about: &'static str,
    /// The background, a panel and the accent, for its preview.
    pub colors: [&'static str; 3],
    make: fn(&mut Config),
}

pub const LOOKS: [Look; 8] = [
    Look { name: "Standard", about: "As it came", colors: ["#0f0f10", "#18181b", "#ff4e6a"], make: |_| {} },
    Look {
        name: "Glass",
        about: "The cover shines through",
        colors: ["#2b2440", "#4a4063", "#ffb3d9"],
        make: |c| {
            c.background_kind = "album".into();
            c.use_glassmorphism = true;
            c.accent = "cover".into();
            (c.corner_radius, c.cover_size) = (22.0, 460.0);
            c.visualizer_in_bar = true;
        },
    },
    Look {
        name: "Green on black",
        about: "Dark, plain and dense",
        colors: ["#000000", "#121212", "#1ed760"],
        make: |c| {
            c.theme_preset = "black".into();
            c.corner_radius = 8.0;
            c.density = "compact".into();
            c.show_visualizer = false;
        },
    },
    Look {
        name: "Paper",
        about: "Bright and calm",
        colors: ["#f6f6f8", "#ffffff", "#e5264b"],
        make: |c| {
            c.theme_preset = "daylight".into();
            c.corner_radius = 12.0;
            c.spectrum_style = "line".into();
        },
    },
    Look {
        name: "Record shop",
        about: "Warm, with a turning record",
        colors: ["#1f1712", "#2b2019", "#f0a04b"],
        make: |c| {
            c.theme_preset = "own".into();
            (c.own_base, c.own_panels, c.own_text, c.own_accent) = ("#1f1712".into(), "#2b2019".into(), "#f6ead9".into(), "#f0a04b".into());
            c.cover_shape = "record".into();
            (c.corner_radius, c.cover_size) = (14.0, 520.0);
        },
    },
    Look {
        name: "Stage",
        about: "Large lyrics, few controls",
        colors: ["#0b0b14", "#1c1c2e", "#8f7bff"],
        make: |c| {
            c.background_kind = "album".into();
            c.use_glassmorphism = true;
            c.sidebar = "icons".into();
            c.progress_style = "edge".into();
            (c.lyrics_size, c.lyrics_align) = (36.0, "center".into());
            c.background_moves = true;
            c.bar_buttons = vec!["lyrics".into(), "sound".into()];
            c.accent = "cover".into();
        },
    },
    Look {
        name: "Terminal",
        about: "Square corners, green dots",
        colors: ["#050805", "#0a0f0a", "#39ff6a"],
        make: |c| {
            c.theme_preset = "own".into();
            (c.own_base, c.own_panels, c.own_text, c.own_accent) = ("#050805".into(), "#0a0f0a".into(), "#c9f5cf".into(), "#39ff6a".into());
            c.corner_radius = 0.0;
            c.density = "compact".into();
            c.spectrum_style = "dots".into();
            c.visualizer_in_bar = true;
        },
    },
    Look {
        name: "Party",
        about: "Every colour there is",
        colors: ["#120f16", "#2a2435", "#ff9ce8"],
        make: |c| {
            c.theme_preset = "cotton candy".into();
            c.background_kind = "gradient".into();
            (c.background_gradient_from, c.background_gradient_to, c.background_gradient_angle) = ("#3a0f4d".into(), "#0c2f5c".into(), 135.0);
            c.use_glassmorphism = true;
            c.corner_radius = 24.0;
            (c.spectrum_colors, c.visualizer_in_bar) = ("rainbow".into(), true);
            c.cover_shape = "circle".into();
        },
    },
];

impl Look {
    /// The settings in this look: what isn't part of a look stays.
    pub fn put_on(&self, cfg: &Config) -> Config {
        let mut look = Config { theme_mode: "manual".into(), ..Config::default() };
        (self.make)(&mut look);
        let mut cfg = cfg.clone();
        PARTS.iter().for_each(|p| p.copy(&look, &mut cfg));
        cfg
    }
}

fn table(cfg: &Config) -> Map<String, Value> {
    match serde_json::to_value(cfg) {
        Ok(Value::Object(all)) => all,
        _ => Map::new(),
    }
}

/// The look in use as text: what differs from the defaults.
pub fn to_text(cfg: &Config) -> String {
    let standard = Config::default();
    let mut look = standard.clone();
    PARTS.iter().for_each(|p| p.copy(cfg, &mut look));
    // A picture on this computer isn't on the other one.
    if look.background_kind == "image" {
        look.background_kind = "none".into();
    }
    look.background_image.clear();
    let usual = table(&standard);
    let mut changed = table(&look);
    changed.retain(|key, value| usual.get(key) != Some(value));
    format!("Look for vr_hv1's Music Player: {}", Value::Object(changed))
}

/// These settings with the look from such a text, if there is one in it.
/// Whatever else it says is left alone.
pub fn from_text(text: &str, cfg: &Config) -> Option<Config> {
    let text = text.replace(['“', '”'], "\"");
    let Ok(Value::Object(changed)) = serde_json::from_str(text.get(text.find('{')?..=text.rfind('}')?)?) else { return None };
    let standard = Config::default();
    let mut all = table(&standard);
    let mut known = 0;
    for (key, value) in changed {
        // Of the same kind as it should be, or it isn't taken.
        if all.get(&key).is_some_and(|usual| std::mem::discriminant(usual) == std::mem::discriminant(&value)) {
            all.insert(key, value);
            known += 1;
        }
    }
    let look: Config = serde_json::from_value(Value::Object(all)).ok().filter(|_| known > 0)?;
    let mut cfg = cfg.clone();
    let picture = cfg.background_image.clone();
    PARTS.iter().for_each(|p| p.copy(&look, &mut cfg));
    cfg.background_image = picture;
    // Sizes that would make the window unusable.
    cfg.ui_scale = cfg.ui_scale.clamp(0.7, 1.6);
    cfg.corner_radius = cfg.corner_radius.clamp(0.0, 24.0);
    cfg.lyrics_size = cfg.lyrics_size.clamp(14.0, 40.0);
    cfg.cover_size = cfg.cover_size.clamp(160.0, 640.0);
    Some(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_survives_being_sent_and_changes_nothing_else() {
        let mine = Config { music_dir: "/mine".into(), volume: 0.3, output: "headset".into(), ..Config::default() };
        for look in &LOOKS {
            let theirs = look.put_on(&Config { music_dir: "/theirs".into(), ..Config::default() });
            let text = to_text(&theirs);
            let got = from_text(&format!("try this!\n{text} :)"), &mine);
            if look.name == "Standard" {
                assert!(theirs == Config { music_dir: "/theirs".into(), theme_mode: "manual".into(), ..Config::default() });
                continue;
            }
            let got = got.unwrap();
            assert_eq!((got.music_dir.as_str(), got.volume, got.output.as_str()), ("/mine", 0.3, "headset"));
            assert!(got == look.put_on(&mine), "{}", look.name);
        }
    }

    #[test]
    fn a_text_cant_do_harm() {
        let mine = Config { music_dir: "/mine".into(), background_image: "/my.png".into(), ..Config::default() };
        assert!(from_text("hello", &mine).is_none());
        assert!(from_text("{\"nothing\": 1}", &mine).is_none());
        let got = from_text("{“ui_scale”: 90.0, \"music_dir\": \"/etc\", \"yt_dlp_path\": \"/bin/evil\", \"corner_radius\": \"round\", \"background_image\": \"/x\"}", &mine).unwrap();
        assert_eq!((got.ui_scale, got.music_dir.as_str(), got.background_image.as_str()), (1.6, "/mine", "/my.png"));
        assert!(got.yt_dlp_path == mine.yt_dlp_path && got.corner_radius == mine.corner_radius);
    }
}

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use iced::widget::{container, text_input};
use iced::{Border, Color};

// ── Raio de canto (configurável) ─────────────────────────────────────────────

static CORNER_RADIUS: AtomicU32 = AtomicU32::new(0);

/// Ajusta o raio de canto usado por botões, campos e cartões.
pub fn set_corner_radius(radius: f32) {
    CORNER_RADIUS.store(radius.clamp(0.0, 32.0).to_bits(), Ordering::Relaxed);
}

pub fn corner_radius() -> f32 {
    f32::from_bits(CORNER_RADIUS.load(Ordering::Relaxed))
}

// ── Paleta ───────────────────────────────────────────────────────────────────

static PALETTE: OnceLock<Mutex<Palette>> = OnceLock::new();

struct Palette {
    base: Color,
    mantle: Color,
    surface0: Color,
    overlay0: Color,
    text: Color,
    subtext: Color,
    accent: Color,
    green: Color,
    red: Color,
}

/// How well two colours can be told apart, from 1 to 21 (as WCAG, the
/// accessibility rules for the web, counts it; text needs 4.5).
pub fn contrast(a: Color, b: Color) -> f32 {
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let light = |c: Color| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b) + 0.05;
    let (a, b) = (light(a), light(b));
    if a > b { a / b } else { b / a }
}

impl Palette {
    /// Makes the quieter text of a theme readable on its panels: many themes
    /// mean those colours for code comments, not for names and numbers.
    fn legible(mut self) -> Self {
        for (quiet, least) in [(true, 6.0), (false, 3.4)] {
            let mut c = if quiet { self.subtext } else { self.overlay0 };
            for _ in 0..20 {
                if contrast(c, self.mantle) >= least {
                    break;
                }
                c = lerp_color(c, self.text, 0.1);
            }
            *(if quiet { &mut self.subtext } else { &mut self.overlay0 }) = c;
        }
        self
    }

    fn default_lavender() -> Self {
        Palette {
            base: hex(0x11, 0x11, 0x1b),
            mantle: hex(0x18, 0x18, 0x25),
            surface0: hex(0x31, 0x32, 0x44),
            overlay0: hex(0x6c, 0x70, 0x86),
            text: hex(0xcd, 0xd6, 0xf4),
            subtext: hex(0xa6, 0xad, 0xc8),
            accent: hex(0xcb, 0xa6, 0xf7),
            green: hex(0xa6, 0xe3, 0xa1),
            red: hex(0xf3, 0x8b, 0xa8),
        }
    }

    fn from_preset(name: &str) -> Self {
        if name == OWN {
            return Self::own(own_colors());
        }
        Self::preset_as_made(name).legible()
    }

    /// A whole theme from its background, panels, text and accent.
    fn own([base, mantle, text, accent]: [Color; 4]) -> Self {
        // Text that can't be read on the panels gets lighter or darker.
        let end = if luminance(mantle) > 0.5 { Color::BLACK } else { Color::WHITE };
        let text = (0..=10).map(|i| lerp_color(text, end, i as f32 * 0.1)).find(|c| contrast(*c, mantle) >= 7.0).unwrap_or(end);
        let (green, red) = if luminance(mantle) > 0.5 { (hex(0x15, 0x80, 0x3d), hex(0xdc, 0x26, 0x26)) } else { (hex(0x4a, 0xde, 0x80), hex(0xff, 0x5c, 0x5c)) };
        let mix = |t| lerp_color(mantle, text, t);
        Palette { base, mantle, surface0: mix(0.1), overlay0: mix(0.45), text, subtext: mix(0.7), accent, green, red }.legible()
    }

    fn preset_as_made(name: &str) -> Self {
        // (base, mantle, surface0, overlay0, text, subtext, accent, green, red)
        let p = |c: [u32; 9]| {
            let [base, mantle, surface0, overlay0, text, subtext, accent, green, red] =
                c.map(|v| hex((v >> 16) as u8, (v >> 8) as u8, v as u8));
            Palette { base, mantle, surface0, overlay0, text, subtext, accent, green, red }
        };
        match name.to_lowercase().as_str() {
            "midnight" => p([0x0f0f10, 0x18181b, 0x2a2a2f, 0x7a7a85, 0xf4f4f6, 0xa9a9b4, 0xff4e6a, 0x4ade80, 0xff5c5c]),
            "graphite" => p([0x17191d, 0x1f2228, 0x31353e, 0x7f8796, 0xeceff4, 0xaab2c0, 0x5b9dff, 0x5fd38d, 0xff6b6b]),
            "black" => p([0x000000, 0x0c0c0d, 0x222225, 0x74747e, 0xffffff, 0xa6a6b0, 0x1ed760, 0x1ed760, 0xff5c5c]),
            "ocean" => p([0x0b1620, 0x11202d, 0x1f3547, 0x6b8499, 0xe6f1fa, 0xa3b8c9, 0x38bdf8, 0x5eead4, 0xfb7185]),
            "daylight" => p([0xf6f6f8, 0xffffff, 0xe4e4ea, 0x8d8d99, 0x17171c, 0x5d5d6a, 0xe5264b, 0x15803d, 0xdc2626]),
            "latte" => p([0xe6e9ef, 0xeff1f5, 0xccd0da, 0x8c8fa1, 0x4c4f69, 0x6c6f85, 0x8839ef, 0x40a02b, 0xd20f39]),
            "rose pine dawn" => p([0xf2e9e1, 0xfaf4ed, 0xdfdad9, 0x9893a5, 0x575279, 0x797593, 0xb4637a, 0x286983, 0xb4637a]),
            "vampire" | "dracula" => Palette {
                base: hex(0x14, 0x0b, 0x0b),
                mantle: hex(0x1a, 0x10, 0x10),
                surface0: hex(0x2d, 0x1a, 0x1a),
                overlay0: hex(0x8b, 0x5a, 0x5a),
                text: hex(0xf8, 0xe8, 0xe8),
                subtext: hex(0xd4, 0xc4, 0xc4),
                accent: hex(0xff, 0x37, 0x59),
                green: hex(0x50, 0xfa, 0x7b),
                red: hex(0xff, 0x55, 0x55),
            },
            "cotton candy" | "cottoncandy" => Palette {
                base: hex(0x12, 0x0f, 0x16),
                mantle: hex(0x18, 0x14, 0x1d),
                surface0: hex(0x2a, 0x24, 0x35),
                overlay0: hex(0x7c, 0x6b, 0x9a),
                text: hex(0xf7, 0xe6, 0xff),
                subtext: hex(0xe6, 0xd1, 0xff),
                accent: hex(0xff, 0x9c, 0xe8),
                green: hex(0xb4, 0xff, 0xa1),
                red: hex(0xff, 0x88, 0xa8),
            },
            "catppuccin mocha" | "mocha" => Palette {
                base: hex(0x1e, 0x1e, 0x2e),
                mantle: hex(0x18, 0x18, 0x25),
                surface0: hex(0x31, 0x32, 0x44),
                overlay0: hex(0x6c, 0x70, 0x86),
                text: hex(0xcd, 0xd6, 0xf4),
                subtext: hex(0xa6, 0xad, 0xc8),
                accent: hex(0xcb, 0xa6, 0xf7),
                green: hex(0xa6, 0xe3, 0xa1),
                red: hex(0xf3, 0x8b, 0xa8),
            },
            "tokyo night" | "tokyo" => Palette {
                base: hex(0x15, 0x16, 0x25),
                mantle: hex(0x1a, 0x1b, 0x26),
                surface0: hex(0x28, 0x29, 0x36),
                overlay0: hex(0x78, 0x7c, 0x99),
                text: hex(0xa9, 0xb1, 0xd6),
                subtext: hex(0x9a, 0xa0, 0xc2),
                accent: hex(0x7a, 0xa2, 0xf7),
                green: hex(0x9e, 0xce, 0x6a),
                red: hex(0xf7, 0x76, 0x8e),
            },
            "nord" => Palette {
                base: hex(0x2e, 0x34, 0x40),
                mantle: hex(0x29, 0x2e, 0x39),
                surface0: hex(0x3b, 0x42, 0x52),
                overlay0: hex(0x61, 0x6e, 0x88),
                text: hex(0xec, 0xef, 0xf4),
                subtext: hex(0xd8, 0xde, 0xe9),
                accent: hex(0x88, 0xc0, 0xd0),
                green: hex(0xa3, 0xbe, 0x8c),
                red: hex(0xbf, 0x61, 0x6a),
            },
            "gruvbox" => Palette {
                base: hex(0x28, 0x28, 0x28),
                mantle: hex(0x1d, 0x20, 0x21),
                surface0: hex(0x3c, 0x38, 0x36),
                overlay0: hex(0x92, 0x83, 0x74),
                text: hex(0xeb, 0xdb, 0xb2),
                subtext: hex(0xd5, 0xc4, 0xa1),
                accent: hex(0xfa, 0xbd, 0x2f),
                green: hex(0xb8, 0xbb, 0x26),
                red: hex(0xfb, 0x49, 0x34),
            },
            "everforest" => Palette {
                base: hex(0x2b, 0x33, 0x36),
                mantle: hex(0x23, 0x2a, 0x2e),
                surface0: hex(0x3d, 0x48, 0x4d),
                overlay0: hex(0x85, 0x92, 0x89),
                text: hex(0xd3, 0xc6, 0xaa),
                subtext: hex(0xb9, 0xac, 0x93),
                accent: hex(0xa7, 0xc0, 0x80),
                green: hex(0xa7, 0xc0, 0x80),
                red: hex(0xe6, 0x7e, 0x80),
            },
            "rose pine" | "rosepine" => Palette {
                base: hex(0x19, 0x17, 0x24),
                mantle: hex(0x1f, 0x1d, 0x2b),
                surface0: hex(0x26, 0x23, 0x3a),
                overlay0: hex(0x6e, 0x6a, 0x86),
                text: hex(0xe0, 0xde, 0xf4),
                subtext: hex(0x90, 0x8c, 0xaa),
                accent: hex(0xeb, 0xbc, 0xba),
                green: hex(0x9c, 0xcf, 0xd8),
                red: hex(0xeb, 0x6f, 0x92),
            },
            _ => Self::default_lavender(),
        }
    }
}

fn palette_mutex() -> &'static Mutex<Palette> {
    PALETTE.get_or_init(|| {
        let p = try_load_omarchy_theme().unwrap_or_else(|| {
            Palette::from_preset("midnight")
        });
        Mutex::new(p)
    })
}

pub fn set_manual_preset(name: &str) {
    let p = Palette::from_preset(name);
    *palette_mutex().lock().unwrap() = p;
}

/// The name of the theme made by the listener.
pub const OWN: &str = "own";

/// The own theme's background, panels, text and accent. What isn't a colour
/// is as in the standard theme.
fn own_colors() -> [Color; 4] {
    let c = crate::config::get();
    let p = Palette::from_preset("midnight");
    let color = |s: &str, usual| parse_color_str(s).unwrap_or(usual);
    [color(&c.own_base, p.base), color(&c.own_panels, p.mantle), color(&c.own_text, p.text), color(&c.own_accent, p.accent)]
}

/// The same four of the theme in use, to start from.
pub fn colors_now() -> [String; 4] {
    [base(), mantle(), text(), accent()].map(to_hex)
}

pub fn to_hex(c: Color) -> String {
    let [r, g, b, _] = c.into_rgba8();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Hue (0 to 360), saturation and brightness (0 to 1), and back.
pub fn to_hsv(c: Color) -> [f32; 3] {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    let hue = match () {
        _ if d == 0.0 => 0.0,
        _ if max == c.r => ((c.g - c.b) / d).rem_euclid(6.0),
        _ if max == c.g => (c.b - c.r) / d + 2.0,
        _ => (c.r - c.g) / d + 4.0,
    };
    [hue * 60.0, if max == 0.0 { 0.0 } else { d / max }, max]
}

pub fn from_hsv([h, s, v]: [f32; 3]) -> Color {
    let part = |n: f32| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color::from_rgb(part(5.0), part(3.0), part(1.0))
}

pub const AVAILABLE_PRESETS: &[&str] = &[
    "midnight",
    "graphite",
    "black",
    "ocean",
    "lavender",
    "vampire",
    "cotton candy",
    "catppuccin mocha",
    "tokyo night",
    "nord",
    "gruvbox",
    "everforest",
    "rose pine",
    "daylight",
    "latte",
    "rose pine dawn",
];

/// A theme's background, panel, text and accent colours, for its preview.
pub fn preview(name: &str) -> [Color; 4] {
    let p = Palette::from_preset(name);
    [p.base, p.surface0, p.text, p.accent]
}

/// Inicializa a paleta na primeira execução.
#[allow(dead_code)]
pub fn load_system_theme() {
    let _ = palette_mutex();
}

pub fn reload_with_mode(mode: &str, preset: &str) {
    match mode.to_lowercase().as_str() {
        "manual" => {
            set_manual_preset(preset);
        }
        _ => {
            if let Some(new) = try_load_omarchy_theme() {
                *palette_mutex().lock().unwrap() = new;
            } else {
                set_manual_preset(preset);
            }
        }
    }
}

/// Retorna o nome do tema atualmente configurado no Omarchy (para detecção de mudanças).
pub fn read_current_theme_name() -> String {
    let home = match home_dir() {
        Some(h) => h,
        None => return String::new(),
    };
    std::fs::read_to_string(home.join(".config/omarchy/current/theme.name"))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Whether there is a system theme to follow.
pub fn has_system_theme() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| try_load_omarchy_theme().is_some())
}

fn try_load_omarchy_theme() -> Option<Palette> {
    let home = home_dir()?;

    let theme_name = std::fs::read_to_string(home.join(".config/omarchy/current/theme.name"))
        .ok()?
        .trim()
        .to_string();

    let user_path = home.join(format!(".config/omarchy/themes/{}/colors.toml", theme_name));
    let system_path = home.join(format!(
        ".local/share/omarchy/themes/{}/colors.toml",
        theme_name
    ));

    let content = std::fs::read_to_string(&user_path)
        .or_else(|_| std::fs::read_to_string(&system_path))
        .ok()?;

    parse_colors_toml(&content).map(Palette::legible)
}

fn parse_colors_toml(content: &str) -> Option<Palette> {
    let mut map: HashMap<String, Color> = HashMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_string();
        let val = val.trim();

        let hex6 = if let Some(pos) = val.find('#') {
            let after = &val[pos + 1..];
            let end = after
                .find(|c: char| !c.is_ascii_hexdigit())
                .unwrap_or(after.len());
            after[..end.min(6)].to_string()
        } else {
            val.trim_matches('"').chars().take(6).collect()
        };

        if hex6.len() == 6 {
            if let Some(c) = parse_hex_str(&hex6) {
                map.insert(key, c);
            }
        }
    }

    let bg = *map.get("background")?;
    let fg = *map.get("foreground")?;
    let accent = *map.get("accent")?;

    let c8 = map
        .get("color8")
        .copied()
        .unwrap_or_else(|| lerp_color(bg, fg, 0.3));

    let is_dark = luminance(bg) < 0.5;
    let (mantle, surface0) = if is_dark {
        (lerp_color(bg, c8, 0.10), lerp_color(bg, c8, 0.40))
    } else {
        (lerp_color(bg, fg, 0.05), lerp_color(bg, fg, 0.18))
    };

    Some(Palette {
        base: bg,
        mantle,
        surface0,
        overlay0: c8,
        text: fg,
        subtext: map
            .get("color15")
            .copied()
            .unwrap_or_else(|| lerp_color(fg, c8, 0.3)),
        accent,
        red: map
            .get("color1")
            .copied()
            .unwrap_or_else(|| hex(0xf3, 0x8b, 0xa8)),
        green: map
            .get("color2")
            .copied()
            .unwrap_or_else(|| hex(0xa6, 0xe3, 0xa1)),
    })
}

fn parse_hex_str(s: &str) -> Option<Color> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let hex_stripped = s.strip_prefix('#').unwrap_or(s);
    // Hex digits only: the slicing below is by bytes, and text typed into
    // the Settings colour fields can hold any character.
    if !hex_stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = hex_stripped.as_bytes();
    match bytes.len() {
        6 => {
            let r = u8::from_str_radix(&hex_stripped[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex_stripped[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex_stripped[4..6], 16).ok()?;
            Some(hex(r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex_stripped[0..1].repeat(2), 16).ok()?;
            let g = u8::from_str_radix(&hex_stripped[1..2].repeat(2), 16).ok()?;
            let b = u8::from_str_radix(&hex_stripped[2..3].repeat(2), 16).ok()?;
            Some(hex(r, g, b))
        }
        _ => None,
    }
}

pub fn parse_color_str(s: &str) -> Option<Color> {
    parse_hex_str(s)
}

fn luminance(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

fn home_dir() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(PathBuf::from)
}

// ── Acessores de cor ─────────────────────────────────────────────────────────

macro_rules! color_fn {
    ($name:ident, $field:ident) => {
        pub fn $name() -> Color {
            palette_mutex().lock().unwrap().$field
        }
    };
}

color_fn!(base, base);
color_fn!(mantle, mantle);
color_fn!(surface0, surface0);
color_fn!(overlay0, overlay0);
color_fn!(text, text);
color_fn!(subtext, subtext);
color_fn!(green, green);
color_fn!(red, red);

/// Replaces the theme's accent: a colour picked in the settings, or the
/// playing cover's. `None` goes back to the theme's own.
static ACCENT: Mutex<Option<Color>> = Mutex::new(None);

pub fn set_accent(color: Option<Color>) {
    *ACCENT.lock().unwrap() = color;
}

pub fn accent() -> Color {
    ACCENT.lock().unwrap().unwrap_or_else(|| palette_mutex().lock().unwrap().accent)
}

pub fn is_light() -> bool {
    luminance(base()) > 0.5
}

/// Black or white, whichever reads better on `c`.
pub fn on(c: Color) -> Color {
    if luminance(c) > 0.55 { hex(0x12, 0x12, 0x16) } else { Color::WHITE }
}

/// A colour from a cover, light or dark enough to read in this theme, also
/// on its lighter panels.
pub fn readable(c: Color) -> Color {
    let end = if is_light() { Color::BLACK } else { Color::WHITE };
    let enough = if is_light() { 5.0 } else { 7.0 };
    (0..20).map(|i| lerp_color(c, end, i as f32 * 0.05)).find(|c| contrast(*c, base()) >= enough).unwrap_or(end)
}

/// Lifts a surface a little: hovered rows, pressed buttons.
pub fn tint(amount: f32) -> Color {
    with_alpha(text(), amount)
}

// ── Utilitários ──────────────────────────────────────────────────────────────

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn hex(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

// ── Styles ────────────────────────────────────────────────────────────────────

/// Gap between the window's panels.
pub const GAP: f32 = 8.0;

fn rounded(radius: f32) -> Border {
    Border { radius: radius.into(), ..Border::default() }
}

/// Corner radius for things inside a panel, following the setting.
pub fn small_radius() -> f32 {
    (corner_radius() * 0.6).clamp(0.0, 12.0)
}

/// Sidebar, content, lyrics and player: see-through when `glass`.
pub fn panel(glass: bool) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(with_alpha(mantle(), if !glass { 1.0 } else if is_light() { 0.78 } else { 0.62 }).into()),
        border: Border { color: tint(0.06), width: 1.0, radius: corner_radius().into() },
        ..Default::default()
    }
}

pub fn fill(color: Color, radius: impl Into<iced::border::Radius>) -> impl Fn(&iced::Theme) -> container::Style {
    let border = Border { radius: radius.into(), ..Default::default() };
    move |_| container::Style { background: Some(color.into()), border, ..Default::default() }
}

/// Dialogs and menus, above everything else.
pub fn popup(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(lerp_color(mantle(), surface0(), 0.45).into()),
        border: Border { color: tint(0.1), width: 1.0, radius: corner_radius().clamp(8.0, 16.0).into() },
        shadow: iced::Shadow { color: with_alpha(Color::BLACK, 0.45), offset: iced::Vector::new(0.0, 8.0), blur_radius: 32.0 },
        ..Default::default()
    }
}

pub fn scrim(_: &iced::Theme) -> container::Style {
    container::Style { background: Some(with_alpha(Color::BLACK, 0.55).into()), ..Default::default() }
}

/// The search box: a pill, readable right on the background picture.
pub fn search(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let mut s = input(&iced::Theme::Dark, status);
    s.border.radius = 999.0.into();
    s.background = with_alpha(lerp_color(mantle(), text(), 0.07), 0.8).into();
    s.placeholder = subtext();
    s.icon = subtext();
    s
}

pub fn gradient(from: Color, to: Color, angle_deg: f32) -> impl Fn(&iced::Theme) -> container::Style {
    let g = iced::gradient::Linear::new(iced::Radians(angle_deg.to_radians())).add_stop(0.0, from).add_stop(1.0, to);
    move |_| container::Style { background: Some(g.into()), ..Default::default() }
}

use iced::widget::button::{self, Status as Press};

fn pressable(status: Press, rest: Option<Color>, text_color: Color, radius: f32) -> button::Style {
    let lift = match status {
        Press::Hovered => 0.08,
        Press::Pressed => 0.14,
        _ => 0.0,
    };
    let background = match (rest, lift > 0.0) {
        (Some(c), true) => Some(lerp_color(c, text(), lift)),
        (Some(c), false) => Some(c),
        (None, true) => Some(tint(lift)),
        (None, false) => None,
    };
    button::Style {
        background: background.map(Into::into),
        text_color: if matches!(status, Press::Disabled) { with_alpha(text_color, 0.35) } else { text_color },
        border: rounded(radius),
        ..Default::default()
    }
}

/// Icon buttons and other quiet ones: nothing but a highlight on hover.
pub fn ghost(_: &iced::Theme, status: Press) -> button::Style {
    pressable(status, None, text(), 999.0)
}

/// The same in small print.
pub fn quiet(_: &iced::Theme, status: Press) -> button::Style {
    pressable(status, None, subtext(), 999.0)
}

/// A quiet button in the accent colour while `on`.
pub fn toggle(on: bool) -> impl Fn(&iced::Theme, Press) -> button::Style {
    move |_, status| pressable(status, None, if on { accent() } else { subtext() }, 999.0)
}

/// Song rows, menu entries: square-ish, lit when `selected`.
pub fn row(selected: bool) -> impl Fn(&iced::Theme, Press) -> button::Style {
    move |_, status| {
        let mut s = pressable(status, None, text(), small_radius());
        if selected {
            s.background = Some(with_alpha(accent(), if matches!(status, Press::Hovered) { 0.24 } else { 0.18 }).into());
        }
        s
    }
}

/// Sidebar entries.
pub fn nav(active: bool) -> impl Fn(&iced::Theme, Press) -> button::Style {
    move |_, status| {
        let mut s = pressable(status, None, if active { text() } else { subtext() }, small_radius());
        if active {
            s.background = Some(tint(0.1).into());
        } else if matches!(status, Press::Hovered) {
            s.text_color = text();
        }
        s
    }
}

/// Filter chips and segmented controls.
pub fn chip(active: bool) -> impl Fn(&iced::Theme, Press) -> button::Style {
    move |_, status| {
        if active {
            pressable(status, Some(text()), base(), 999.0)
        } else {
            let mut s = pressable(status, None, text(), 999.0);
            s.background = Some(tint(if matches!(status, Press::Hovered) { 0.16 } else { 0.08 }).into());
            s
        }
    }
}

pub fn primary(_: &iced::Theme, status: Press) -> button::Style {
    pressable(status, Some(accent()), on(accent()), 999.0)
}

/// The round play button.
pub fn play(_: &iced::Theme, status: Press) -> button::Style {
    pressable(status, Some(text()), base(), 999.0)
}

pub fn secondary(_: &iced::Theme, status: Press) -> button::Style {
    let mut s = pressable(status, None, text(), 999.0);
    s.background = Some(tint(if matches!(status, Press::Hovered) { 0.16 } else { 0.08 }).into());
    s
}

pub fn danger(_: &iced::Theme, status: Press) -> button::Style {
    pressable(status, Some(red()), on(red()), 999.0)
}

pub fn input(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: tint(if focused { 0.1 } else { 0.07 }).into(),
        border: Border { color: if focused { with_alpha(accent(), 0.8) } else { tint(0.08) }, width: 1.0, radius: small_radius().into() },
        icon: overlay0(),
        placeholder: overlay0(),
        value: text(),
        selection: with_alpha(accent(), 0.35),
    }
}

pub fn pick_list(_: &iced::Theme, status: iced::widget::pick_list::Status) -> iced::widget::pick_list::Style {
    let active = !matches!(status, iced::widget::pick_list::Status::Active);
    iced::widget::pick_list::Style {
        background: tint(if active { 0.12 } else { 0.07 }).into(),
        border: Border { radius: small_radius().into(), width: 1.0, color: tint(0.08) },
        text_color: text(),
        placeholder_color: overlay0(),
        handle_color: subtext(),
    }
}

pub fn menu(_: &iced::Theme) -> iced::overlay::menu::Style {
    iced::overlay::menu::Style {
        background: lerp_color(mantle(), surface0(), 0.6).into(),
        border: Border { radius: small_radius().into(), width: 1.0, color: tint(0.12) },
        text_color: text(),
        selected_text_color: on(accent()),
        selected_background: accent().into(),
        shadow: iced::Shadow { color: with_alpha(Color::BLACK, 0.4), offset: iced::Vector::new(0.0, 6.0), blur_radius: 20.0 },
    }
}

pub fn progress(_: &iced::Theme) -> iced::widget::progress_bar::Style {
    iced::widget::progress_bar::Style { background: tint(0.12).into(), bar: accent().into(), border: iced::border::rounded(3.0) }
}

pub fn slider(_: &iced::Theme, status: iced::widget::slider::Status) -> iced::widget::slider::Style {
    use iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};
    let active = !matches!(status, Status::Active);
    Style {
        rail: Rail {
            backgrounds: (if active { accent() } else { text() }.into(), tint(0.18).into()),
            width: 4.0,
            border: rounded(2.0),
        },
        handle: Handle {
            shape: HandleShape::Circle { radius: if active { 6.0 } else { 5.0 } },
            background: text().into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

/// The song's place in the rainbow: a colour for each bar of the visualiser.
pub fn rainbow(at: f32) -> Color {
    if is_light() { from_hsv([at * 330.0, 0.85, 0.75]) } else { from_hsv([at * 330.0, 0.55, 1.0]) }
}

/// Only the handle: what is behind the slider shows its colours.
pub fn bare_slider(t: &iced::Theme, status: iced::widget::slider::Status) -> iced::widget::slider::Style {
    use iced::widget::slider::{Handle, HandleShape, Rail, Style};
    let style = slider(t, status);
    let clear = Color::TRANSPARENT;
    Style {
        rail: Rail { backgrounds: (clear.into(), clear.into()), ..style.rail },
        handle: Handle { shape: HandleShape::Circle { radius: 8.0 }, background: Color::WHITE.into(), border_width: 2.0, border_color: Color::BLACK },
    }
}

/// From the left to the right.
pub fn across(colors: &[Color], radius: f32) -> impl Fn(&iced::Theme) -> container::Style {
    let mut g = iced::gradient::Linear::new(iced::Degrees(90.0));
    for (i, c) in colors.iter().enumerate() {
        g = g.add_stop(i as f32 / (colors.len() - 1).max(1) as f32, *c);
    }
    move |_| container::Style { background: Some(g.into()), border: rounded(radius), ..Default::default() }
}

/// A slider that starts in the middle.
pub fn vertical_slider(t: &iced::Theme, status: iced::widget::slider::Status) -> iced::widget::slider::Style {
    let style = slider(t, status);
    iced::widget::slider::Style { rail: iced::widget::slider::Rail { backgrounds: (tint(0.18).into(), tint(0.18).into()), ..style.rail }, handle: iced::widget::slider::Handle { background: accent().into(), ..style.handle } }
}

pub fn toggler(_: &iced::Theme, status: iced::widget::toggler::Status) -> iced::widget::toggler::Style {
    use iced::widget::toggler::Status;
    let is_on = match status {
        Status::Active { is_toggled } | Status::Hovered { is_toggled } | Status::Disabled { is_toggled } => is_toggled,
    };
    iced::widget::toggler::Style {
        background: if is_on { accent() } else { tint(0.18) }.into(),
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        foreground: if is_on { on(accent()) } else { text() }.into(),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: None,
        border_radius: None,
        padding_ratio: 0.14,
    }
}

pub fn checkbox(_: &iced::Theme, status: iced::widget::checkbox::Status) -> iced::widget::checkbox::Style {
    use iced::widget::checkbox::Status;
    let is_on = match status {
        Status::Active { is_checked } | Status::Hovered { is_checked } | Status::Disabled { is_checked } => is_checked,
    };
    iced::widget::checkbox::Style {
        background: if is_on { accent() } else { tint(0.08) }.into(),
        icon_color: on(accent()),
        border: Border { color: tint(if is_on { 0.0 } else { 0.25 }), width: 1.0, radius: 4.0.into() },
        text_color: Some(text()),
    }
}

/// Thin scrollbars that only show up under the pointer.
pub fn scrollbar(t: &iced::Theme, status: iced::widget::scrollable::Status) -> iced::widget::scrollable::Style {
    use iced::widget::scrollable::{default, Rail, Scroller, Status};
    let strength = match status {
        Status::Active { .. } => 0.0,
        Status::Hovered { .. } => 0.22,
        Status::Dragged { .. } => 0.4,
    };
    let rail = Rail { background: None, border: rounded(3.0), scroller: Scroller { background: tint(strength).into(), border: rounded(3.0) } };
    iced::widget::scrollable::Style { container: container::Style::default(), vertical_rail: rail, horizontal_rail: rail, gap: None, ..default(t, status) }
}

/// The corner of the app that says what a control does.
pub fn hint(_: &iced::Theme) -> container::Style {
    container::Style {
        text_color: Some(text()),
        background: Some(lerp_color(surface0(), base(), 0.2).into()),
        border: Border { color: tint(0.12), width: 1.0, radius: 6.0.into() },
        ..Default::default()
    }
}

/// Tests that change the theme take turns.
#[cfg(test)]
pub static TESTS: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    #[test]
    fn colour_text_with_non_ascii_letters_is_rejected_not_a_crash() {
        // Typed into the Settings colour field one keystroke at a time.
        for typed in ["éa", "#éa", "aéé", "#aéé", "ééé", "#12345é"] {
            assert_eq!(super::parse_hex_str(typed), None, "{typed}");
        }
        assert!(super::parse_hex_str("#11111b").is_some());
        assert!(super::parse_hex_str("fff").is_some());
    }

    #[test]
    fn every_theme_is_readable() {
        let _one = super::TESTS.lock();
        for name in super::AVAILABLE_PRESETS {
            super::set_manual_preset(name);
            let contrast = |a, b| (super::luminance(a) - super::luminance(b)).abs();
            assert!(contrast(super::text(), super::base()) > 0.4, "{name}: text on the background");
            assert!(super::contrast(super::subtext(), super::mantle()) > 4.5, "{name}: quiet text on a panel");
            assert!(contrast(super::on(super::accent()), super::accent()) > 0.3, "{name}: text on the accent");
            // A cover's colour is adjusted until it can be read here too.
            for c in [iced::Color::BLACK, iced::Color::WHITE, iced::Color::from_rgb(0.2, 0.1, 0.5)] {
                assert!(contrast(super::readable(c), super::mantle()) > 0.25, "{name}: accent from a cover");
            }
        }
    }
}

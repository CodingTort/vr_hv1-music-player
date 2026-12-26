//! The settings. Everything takes effect at once and saves itself.

use iced::font::Weight;
use iced::widget::{button, column, container, pick_list, row, scrollable, slider, space, text_input, toggler};
use iced::{Center, Color, Fill};

use super::songs::thin;
use super::{chip, heading, home, icon_button, labelled, one_line, quiet, text, El};
use crate::app::{count, App, Message, Page, Section, Set, LIST_ID};
use crate::config::HOME_SECTIONS;
use crate::lang::{self, Reader};
use crate::lyrics::Want;
use crate::persist::{self, TableColumn};
use crate::ui::{icons, theme};

const SECTIONS: [(Section, &str); 6] = [
    (Section::Look, "Appearance"),
    (Section::Layout, "Layout"),
    (Section::Lyrics, "Lyrics & languages"),
    (Section::Video, "Video"),
    (Section::Library, "Library & playback"),
    (Section::Bot, "Discord bot & about"),
];

pub fn view(app: &App, section: Section) -> El<'_> {
    let tabs = row(SECTIONS.map(|(s, label)| chip(label, s == section, Message::Go(Page::Settings(s))))).spacing(8).wrap();
    let groups = match section {
        Section::Look => look(app),
        Section::Layout => layout(app),
        Section::Lyrics => lyrics(app),
        Section::Video => video(app),
        Section::Library => library(app),
        Section::Bot => bot(app),
    };
    let body = container(groups.spacing(16)).max_width(860).padding(iced::Padding::from([4, 24]).bottom(32));
    column![
        container(heading("Settings", 28.0)).padding(iced::Padding::from([0, 24]).top(22).bottom(14)),
        container(tabs).padding(iced::Padding::from([0, 24]).bottom(14)),
        scrollable(container(body).width(Fill)).id(LIST_ID).height(Fill).direction(thin()).style(theme::scrollbar),
    ]
    .into()
}

type Groups<'a> = iced::widget::Column<'a, Message>;

/// A titled card of settings with lines between them.
fn group<'a>(name: &'a str, items: Vec<El<'a>>) -> El<'a> {
    let mut c = column![];
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            c = c.push(container(space()).width(Fill).height(1).style(theme::fill(theme::tint(0.06), 0.0)));
        }
        c = c.push(item);
    }
    let title = container(one_line(name, 13.0).weight(Weight::Semibold).color(theme::subtext())).padding([0, 4]);
    column![title, container(c).padding([4, 18]).width(Fill).style(theme::fill(theme::tint(0.045), theme::corner_radius().min(16.0)))].spacing(8).into()
}

/// A setting: its name, what it does, and the control.
fn item<'a>(name: &'a str, about: impl Into<String>, control: impl Into<El<'a>>) -> El<'a> {
    let about = about.into();
    let mut words = column![text(name).size(14).font(icons::ui(Weight::Medium))].spacing(2).width(Fill);
    if !about.is_empty() {
        words = words.push(text(about).size(12.5).color(theme::subtext()));
    }
    row![words, control.into()].spacing(20).padding([12, 0]).align_y(Center).into()
}

/// A setting whose control needs the full width.
fn wide<'a>(name: &'a str, about: impl Into<String>, control: impl Into<El<'a>>) -> El<'a> {
    column![item(name, about, space()), container(control).padding(iced::Padding::ZERO.bottom(14))].into()
}

fn switch<'a>(on: bool, set: fn(bool) -> Set) -> El<'a> {
    toggler(on).on_toggle(move |v| Message::Set(set(v))).size(22).style(theme::toggler).into()
}

/// A few choices side by side.
fn choices<'a>(now: &str, all: &[(&'a str, &'a str)], set: impl Fn(&str) -> Set) -> El<'a> {
    row(all.iter().map(|(id, label)| chip(*label, now == *id, Message::Set(set(id))))).spacing(6).wrap().into()
}

fn slide<'a>(range: std::ops::RangeInclusive<f32>, step: f32, value: f32, shown: String, set: fn(f32) -> Set) -> El<'a> {
    row![slider(range, value, move |v| Message::Set(set(v))).step(step).width(170).style(theme::slider), container(quiet(shown, 13.0)).width(56).align_x(iced::Alignment::End)].spacing(10).align_y(Center).into()
}

fn line<'a>(hint: &str, value: &str, set: fn(String) -> Set) -> text_input::TextInput<'a, Message> {
    text_input(hint, value).on_input(move |v| Message::Set(set(v))).font(icons::ui(Weight::Normal)).size(13).padding([8, 12]).style(theme::input)
}

fn pick<'a, T: ToString + PartialEq + Clone + 'a>(all: Vec<T>, now: Option<T>, set: impl Fn(T) -> Set + 'a) -> El<'a> {
    pick_list(all, now, move |v| Message::Set(set(v))).width(270).font(icons::ui(Weight::Normal)).text_size(13).padding([8, 12]).menu_height(320).style(theme::pick_list).menu_style(theme::menu).into()
}

/// A colour to press.
fn dot<'a>(c: Color, on: bool, message: Message) -> El<'a> {
    let ring = if on { theme::text() } else { Color::TRANSPARENT };
    let inner = container(space()).width(24).height(24).style(theme::fill(c, 999.0));
    button(inner)
        .padding(3)
        .style(move |_, _| button::Style { border: iced::Border { color: ring, width: 2.0, radius: 999.0.into() }, ..Default::default() })
        .on_press(message)
        .into()
}

// ── Appearance ────────────────────────────────────────────────────────────────

fn title_case(s: &str) -> String {
    s.split(' ').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

fn look(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let auto = c.theme_mode == "auto" && theme::has_system_theme();
    let themes = row(theme::AVAILABLE_PRESETS.iter().map(|name| {
        let [base, surface, words, accent] = theme::preview(name);
        let on = !auto && c.theme_preset == *name;
        let bar = |color, w: f32| container(space()).width(w).height(5).style(theme::fill(color, 3.0));
        let sample = container(row![container(space()).width(24).height(32).style(theme::fill(surface, 4.0)), column![bar(words, 46.0), bar(theme::with_alpha(words, 0.5), 32.0), bar(accent, 40.0)].spacing(5)].spacing(8).align_y(Center))
            .center_x(Fill)
            .center_y(56)
            .style(theme::fill(base, 8.0));
        let ring = if on { theme::accent() } else { theme::tint(0.12) };
        let label = one_line(title_case(name), 12.0).weight(if on { Weight::Semibold } else { Weight::Normal });
        button(column![container(sample).padding(2).style(move |_| container::Style { border: iced::Border { color: ring, width: 2.0, radius: 10.0.into() }, ..Default::default() }), container(label).center_x(Fill)].spacing(5))
            .width(118)
            .padding(3)
            .style(|_, _| button::Style { text_color: theme::text(), ..Default::default() })
            .on_press(Message::Set(Set::Preset(name.to_string())))
            .into()
    }))
    .spacing(8)
    .wrap();

    const ACCENTS: [&str; 10] = ["#ff4e6a", "#ff7a45", "#f5b83d", "#5fd068", "#2fc6b0", "#3ea6ff", "#6f8cff", "#a97bff", "#f07ad8", "#e8e8ee"];
    let custom = !matches!(c.accent.as_str(), "theme" | "cover");
    let hex = if custom { c.accent.as_str() } else { "" };
    let accents = row![chip("Theme's own", c.accent == "theme", Message::Set(Set::Accent("theme".into()))), chip("From the cover", c.accent == "cover", Message::Set(Set::Accent("cover".into())))]
        .extend(ACCENTS.map(|a| dot(theme::parse_color_str(a).unwrap_or(Color::WHITE), c.accent == a, Message::Set(Set::Accent(a.into())))))
        .push(line("#rrggbb", hex, Set::Accent).width(100))
        .spacing(7)
        .align_y(Center)
        .wrap();

    let scales: [(f32, &str); 6] = [(0.8, "80%"), (0.9, "90%"), (1.0, "100%"), (1.1, "110%"), (1.25, "125%"), (1.5, "150%")];
    let mut back = vec![item(
        "Background",
        "",
        choices(&c.background_kind, &[("none", "Theme"), ("album", "Album cover"), ("gradient", "Gradient"), ("color", "Colour"), ("image", "Picture")], |k| Set::Background(k.into())),
    )];
    match c.background_kind.as_str() {
        "color" => back.push(item("Colour", "", line("#rrggbb", &c.background_color, Set::BackgroundColor).width(130))),
        "gradient" => {
            back.push(item("From, to", "", row![line("#rrggbb", &c.background_gradient_from, Set::GradientFrom).width(110), line("#rrggbb", &c.background_gradient_to, Set::GradientTo).width(110)].spacing(8)));
            back.push(item("Direction", "", slide(0.0..=360.0, 5.0, c.background_gradient_angle, format!("{:.0}°", c.background_gradient_angle), Set::GradientAngle)));
        }
        "image" => back.push(item("Picture", "", row![line("Path to a picture", &c.background_image, Set::BackgroundImage).width(260), labelled(icons::IMAGE, "Browse", theme::secondary, Message::PickBackground)].spacing(8).align_y(Center))),
        _ => {}
    }
    if c.background_kind != "none" {
        back.push(item("See-through panels", "The background shines through the panels.", switch(c.use_glassmorphism, Set::Glass)));
    }

    let mut theme = vec![wide("Colours", "", themes), wide("Accent", "The colour of buttons and of what is playing.", accents)];
    if theme::has_system_theme() {
        theme.insert(1, item("Follow the system's theme", "Uses your Omarchy theme and changes along with it.", switch(auto, Set::FollowSystem)));
    }

    column![
        group("Theme", theme),
        group("Background", back),
        group("Shape and text", vec![
            item("Font", "", pick(app.fonts.clone(), Some(c.ui_font.clone()), Set::Font)),
            item("Size of everything", "", row(scales.map(|(v, label)| chip(label, (c.ui_scale - v).abs() < 0.01, Message::Set(Set::Scale(v))))).spacing(6).wrap()),
            item("Round corners", "", slide(0.0..=24.0, 1.0, c.corner_radius, format!("{:.0} px", c.corner_radius), Set::Radius)),
            item("Compact lists", "Smaller rows and covers, so more fits.", switch(c.density == "compact", Set::Compact)),
        ]),
    ]
}

// ── Layout ────────────────────────────────────────────────────────────────────

fn layout(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let on_off = |b| if b { "b" } else { "a" };
    let up = |message| button(icons::icon(icons::KEYBOARD_ARROW_UP, 18.0)).padding(6).style(theme::ghost).on_press_maybe(message);
    let on = |id: &str| c.home_sections.iter().any(|h| h == id);
    let home_items = c.home_sections.iter().map(String::as_str).chain(HOME_SECTIONS.into_iter().filter(|s| !on(s))).enumerate().map(|(i, id)| {
        let shown = on(id);
        let name = id.to_string();
        let move_up = up((shown && i > 0).then(|| Message::Set(Set::HomeUp(id.to_string()))));
        let toggle = toggler(shown).on_toggle(move |v| Message::Set(Set::HomeSection(name.clone(), v))).size(22).style(theme::toggler);
        item(home::section_name(id), "", row![move_up, toggle].spacing(8).align_y(Center))
    });
    let home_items = home_items.collect();

    let cols = persist::get(|db| db.table_columns.clone());
    let columns = row(TableColumn::all().iter().map(|&t| chip(if t == TableColumn::TrackNumber { "Number" } else { t.label() }, cols.contains(&t), Message::ToggleColumn(t)))).spacing(6).wrap();

    column![
        group("Window", vec![
            item("Sidebar", "In a narrow window it shrinks to icons by itself.", choices(&c.sidebar, &[("full", "Full"), ("icons", "Icons"), ("hidden", "Hidden")], |k| Set::Sidebar(k.into()))),
            item("Player bar", "", choices(on_off(c.player_position == "top"), &[("a", "Bottom"), ("b", "Top")], |k| Set::PlayerTop(k == "b"))),
            item("Progress bar", "", choices(on_off(c.progress_style == "edge"), &[("a", "Under the buttons"), ("b", "Along the edge")], |k| Set::EdgeProgress(k == "b"))),
            item("Lyrics panel", "Drag its edge to resize it.", choices(on_off(c.panel_side == "left"), &[("a", "Right"), ("b", "Left")], |k| Set::PanelLeft(k == "b"))),
        ]),
        group("Player", vec![
            item("Visualiser", "Bars that move with the music, on the Now Playing page.", switch(c.show_visualizer, Set::Visualizer)),
            item("Also in the player bar", "Softly, behind the buttons. Everything redraws 30 times a second for it.", switch(c.visualizer_in_bar, Set::VisualizerInBar)),
            item("Visualiser style", "", choices(on_off(c.spectrum_style == "mirrored"), &[("b", "Mirrored"), ("a", "From the bottom")], |k| Set::Mirrored(k == "b"))),
            item("Cover size", "On the Now Playing page, if there is room.", slide(160.0..=640.0, 10.0, c.cover_size, format!("{:.0} px", c.cover_size), Set::CoverSize)),
        ]),
        group("Song lists", vec![
            item("Tidy names", "Shows songs from YouTube as title and artist, without “Official MV” and channel names. Your files don't change.", switch(c.clean_titles, Set::CleanTitles)),
            wide("Columns", "Right-click the column names in a list to put them in another order.", columns),
        ]),
        group("Home page", home_items),
    ]
}

// ── Lyrics ────────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct Language(String);

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == "auto" { write!(f, "The system's language") } else { f.write_str(lang::name(&self.0)) }
    }
}

fn lyrics(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let targets = std::iter::once("auto").chain(lang::LANGUAGES.iter().map(|(c, _)| *c)).map(|c| Language(c.into())).collect();
    let extra = |want: Want| toggler(want.is_on(c)).on_toggle(move |v| Message::Set(Set::Extra(want, v))).size(22).style(theme::toggler);

    let mut languages: Vec<El<'_>> = Vec::new();
    for (code, songs) in &app.languages {
        let have = lang::downloaded(code);
        let about = match lang::reader(code) {
            Reader::Chinese if have.is_some() => "Pinyin, with a downloaded dictionary".to_string(),
            Reader::Chinese => "Pinyin; its dictionary (2 MB) is downloaded with the first song".into(),
            Reader::Japanese => "Furigana and romaji, made on this computer".into(),
            Reader::Korean => "Romaja, made on this computer".into(),
            Reader::Table(_) => "Pronunciation, made on this computer".into(),
            Reader::Online => "Pronunciation, by Google Translate".into(),
            Reader::NotNeeded => "Written in Latin letters already".into(),
            Reader::None => "There is no reliable pronunciation for it yet".into(),
        };
        let end: El<'_> = match have {
            Some(bytes) => row![quiet(format!("{:.1} MB", bytes as f64 / 1e6), 12.5), icon_button(icons::DELETE, 18.0, "Remove the download", Some(Message::RemoveLanguage(code)))].spacing(6).align_y(Center).into(),
            None => space().into(),
        };
        languages.push(item(lang::name(code), format!("{} · {about}", count(*songs, "song", "songs")), end));
    }
    if languages.is_empty() {
        languages.push(item("None yet", "The languages of your songs show up here.", space()));
    }

    column![
        group("Lyrics", vec![
            item("Look for lyrics online", "On LRCLIB, a free collection, which is sent the song's name, artist and length, and in YouTube's captions.", switch(c.lyrics_online, Set::LyricsOnline)),
            item("Text size", "", slide(14.0..=40.0, 1.0, c.lyrics_size, format!("{:.0} px", c.lyrics_size), Set::LyricsSize)),
            item("Alignment", "", choices(&c.lyrics_align, &[("left", "Left"), ("center", "Centre")], |k| Set::LyricsCentered(k == "center"))),
        ]),
        group("Under and over each line", vec![
            item("Translation", "Made by Google Translate: while this is on, the lyrics you open are sent there.", extra(Want::Translation)),
            item("Translate to", "", pick(targets, Some(Language(c.translate_to.clone())), |l: Language| Set::TranslateTo(l.0))),
            item("Pronunciation", "In Latin letters: romaji, pinyin, romaja and so on. For Arabic, Hebrew and the languages of India, Google Translate is asked.", extra(Want::Pronunciation)),
            item("Furigana", "Over the kanji of Japanese songs.", extra(Want::Furigana)),
            item("Pinyin above", "Over the characters of Chinese songs.", extra(Want::PinyinAbove)),
        ]),
        group("Languages of your songs", languages),
    ]
}

// ── Video ─────────────────────────────────────────────────────────────────────

fn video(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let qualities: [(u32, &str); 9] = [(0, "Auto"), (240, "240p"), (360, "360p"), (480, "480p"), (720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K"), (4320, "8K")];
    column![group("Video", vec![
        wide("Quality", "Auto picks what fits the window. If a video isn't available in the chosen quality, the next lower one plays.", row(qualities.map(|(q, label)| chip(label, c.video_quality == q, Message::Set(Set::VideoQuality(q))))).spacing(6).wrap()),
        item("Decode on the graphics card", "Lighter on the processor, but takes video memory. If it doesn't work, the processor takes over.", switch(c.video_hardware, Set::VideoHardware)),
        item("Hold the picture back", "If the picture is ahead of the sound, as with some Bluetooth headphones.", slide(0.0..=600.0, 10.0, c.video_delay_ms as f32, format!("{} ms", c.video_delay_ms), |v| Set::VideoDelay(v as i32))),
        item("Where it comes from", "Straight from YouTube while you watch; nothing is saved. The sound is always your own file.", space()),
    ])]
}

// ── Library ───────────────────────────────────────────────────────────────────

fn library(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let formats = [("mp3", "MP3"), ("m4a", "M4A"), ("opus", "Opus"), ("flac", "FLAC")];
    let qualities = [("128K", "128"), ("192K", "192"), ("256K", "256"), ("320K", "320"), ("0", "Best")];
    let hidden = app.hidden.len();
    let mut lib = vec![
        item("Music folder", "", row![line("~/Music", &c.music_dir, Set::MusicDir).width(240), icon_button(icons::FOLDER_OPEN, 20.0, "Browse", Some(Message::PickFolder))].spacing(6).align_y(Center)),
        item("New songs", format!("{} in your library", count(app.library.len(), "song", "songs")), labelled(icons::REFRESH, "Look again", theme::secondary, Message::Rescan)),
    ];
    if hidden > 0 {
        lib.push(item("Hidden artists and albums", hidden.to_string(), labelled(icons::VISIBILITY, "Show all", theme::secondary, Message::Unhide)));
    }
    column![
        group("Library", lib),
        group("Adding from YouTube", vec![
            item("Format", "", choices(&c.yt_dlp_format, &formats, |f| Set::DownloadFormat(f.into()))),
            item("Quality", "In kilobits per second.", choices(&c.yt_dlp_quality, &qualities, |q| Set::DownloadQuality(q.into()))),
        ]),
        group("Playback", vec![
            item("Arrow keys jump by", "", choices(&c.seek_step.to_string(), &[("5", "5 s"), ("10", "10 s"), ("15", "15 s"), ("30", "30 s")], |n| Set::SeekStep(n.parse().unwrap_or(5)))),
            item("Tell me when a song starts", "A notification with its name.", switch(c.notifications, Set::Notifications)),
            item("Keyboard shortcuts", "", labelled(icons::KEYBOARD, "Show", theme::secondary, Message::OpenDialog(crate::app::Dialog::Shortcuts))),
        ]),
    ]
}

fn bot(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    column![
        group("Discord bot", vec![
            item("The bot's data folder", "Where YoutubeMusicDiscordBot keeps its queue.", line("Folder", &c.bot_data_dir, Set::BotDir).width(300)),
            item("Get its queue as a playlist", "", labelled(icons::SMART_TOY, "Get", theme::secondary, Message::GetFromBot)),
        ]),
        group("About", vec![
            item(crate::app::APP_NAME, format!("Version {}. Free software (MIT), built on lavanda.", env!("CARGO_PKG_VERSION")), space()),
            item("Thanks to", "LRCLIB for the lyrics, yt-dlp and FFmpeg for YouTube, MeCab for Japanese, the phrase-pinyin-data and OpenCC projects for Chinese, and Inter and Material Symbols for the look.", space()),
        ]),
    ]
}

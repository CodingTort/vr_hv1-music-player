//! The settings. Everything takes effect at once and saves itself.

use iced::font::Weight;
use iced::widget::{button, column, container, pick_list, row, scrollable, slider, space, text_input, toggler, vertical_slider};
use iced::{Center, Color, Fill};

use super::songs::thin;
use super::{chip, heading, hint, home, icon_button, labelled, one_line, quiet, sidebar, text, El};
use crate::app::{count, App, ColorOf, Dialog, KeyEditor, Menu, Message, Page, Row, Section, Set, LIST_ID};
use crate::audio::dsp;
use crate::defaults::Part;
use crate::lang::{self, Reader};
use crate::looks::{self, LOOKS};
use crate::lyrics::Want;
use crate::persist::{self, TableColumn};
use crate::ui::{icons, theme};

/// With what "Revert this page" reverts, where there is more than one card.
const SECTIONS: [(Section, &str, &[Part]); 8] = [
    (Section::Look, "Appearance", &[Part::Theme, Part::Background, Part::Shape]),
    (Section::Layout, "Layout", &[Part::Window, Part::Habits, Part::Sidebar, Part::Buttons, Part::Player, Part::Lists, Part::Home]),
    (Section::Sound, "Sound & playback", &[Part::Sound, Part::Equalizer, Part::Playback]),
    (Section::Lyrics, "Lyrics & languages", &[Part::Lyrics, Part::LyricsLook, Part::LyricsExtras]),
    (Section::Video, "Video", &[]),
    (Section::Library, "Library", &[Part::Library, Part::Downloads]),
    (Section::Phone, "Phone", &[]),
    (Section::Bot, "Discord & about", &[]),
];

pub fn view(app: &App, section: Section) -> El<'_> {
    let tabs = row(SECTIONS.map(|(s, label, _)| chip(label, s == section, Message::Go(Page::Settings(s))))).spacing(8).wrap();
    let all = SECTIONS.iter().find(|(s, ..)| *s == section).map_or(&[][..], |(_, _, parts)| parts);
    let groups = match section {
        Section::Look => look(app),
        Section::Layout => layout(app),
        Section::Sound => sound(app),
        Section::Lyrics => lyrics(app),
        Section::Video => video(app),
        Section::Library => library(app),
        Section::Phone => phone(app),
        Section::Bot => bot(app),
    };
    let body = container(groups.spacing(16)).max_width(860).padding(iced::Padding::from([4, 24]).bottom(32));
    column![
        container(row![heading("Settings", 28.0).width(Fill), revert(app, all, "Revert this page to default")].align_y(iced::Alignment::End))
            .max_width(860)
            .padding(iced::Padding::from([0, 24]).top(22).bottom(14)),
        container(tabs).padding(iced::Padding::from([0, 24]).bottom(14)),
        scrollable(container(body).width(Fill)).id(LIST_ID).height(Fill).direction(thin()).style(theme::scrollbar),
    ]
    .into()
}

type Groups<'a> = iced::widget::Column<'a, Message>;

/// Puts these parts back to their defaults: greyed out when they are there
/// already, with "Undo" beside it once used.
fn revert<'a>(app: &App, parts: &'static [Part], label: &'a str) -> El<'a> {
    if parts.is_empty() {
        return space().into();
    }
    let small = |label: El<'a>, set: Option<Set>| button(label).padding([3, 10]).style(theme::quiet).on_press_maybe(set.map(Message::Set));
    let undo = app.reverted.as_ref().is_some_and(|r| r.parts == parts);
    let label = row![icons::icon(icons::HISTORY, 15.0), text(label).size(12.5)].spacing(5).align_y(Center);
    row![undo.then(|| small(text("Undo").size(12.5).into(), Some(Set::UndoRevert))), small(label.into(), (!app.is_default(parts)).then_some(Set::Revert(parts)))].spacing(4).into()
}

/// A titled card of settings with lines between them.
fn group<'a>(app: &App, name: &'a str, parts: &'static [Part], items: Vec<El<'a>>) -> El<'a> {
    let mut c = column![];
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            c = c.push(container(space()).width(Fill).height(1).style(theme::fill(theme::tint(0.06), 0.0)));
        }
        c = c.push(item);
    }
    let title = one_line(name, 13.0).weight(Weight::Semibold).color(theme::subtext()).width(Fill);
    let title = row![title, revert(app, parts, "Revert to default")].align_y(Center).padding(iced::Padding::ZERO.left(4));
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

fn line<'a>(hint: &str, value: &str, set: impl Fn(String) -> Set + 'a) -> text_input::TextInput<'a, Message> {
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

/// A colour: press it for the sliders, or type it.
fn color<'a>(app: &App, which: ColorOf) -> El<'a> {
    let shown = theme::fill(which.color(&app.cfg), 7.0);
    let swatch = button(container(space()).width(40).height(26).style(shown)).padding(2).style(|_, _| button::Style { border: iced::Border { color: theme::tint(0.3), width: 1.0, radius: 9.0.into() }, ..Default::default() });
    let text = which.text(&app.cfg);
    let text = if matches!(text.as_str(), "theme" | "cover") { "" } else { &text };
    row![hint(swatch.on_press(Message::OpenMenu(Menu::Color(which))), "Choose a colour"), line("#rrggbb", text, move |v| Set::Color(which, v)).width(100)].spacing(8).align_y(Center).into()
}

/// Which of some things are there, and in what order.
fn rows<'a>(app: &App, which: Row, name_of: fn(&str) -> &'static str) -> Vec<El<'a>> {
    let (shown, rest) = which.of(&app.cfg);
    let there = shown.len();
    let entry = |(i, id): (usize, String)| {
        let on = i < there;
        let up = (on && i > 0).then(|| Message::Set(Set::MoveUp(which, id.clone())));
        let up = button(icons::icon(icons::KEYBOARD_ARROW_UP, 18.0)).padding(5).style(theme::ghost).on_press_maybe(up);
        let name = text(name_of(&id)).size(14).font(icons::ui(Weight::Medium)).width(Fill);
        let toggle = toggler(on).on_toggle(move |v| Message::Set(Set::Shown(which, id.clone(), v))).size(22).style(theme::toggler);
        row![name, up, toggle].spacing(8).padding([6, 0]).align_y(Center).into()
    };
    shown.into_iter().chain(rest).enumerate().map(entry).collect()
}

/// A card to press, with a picture of what it does, lit when it is in use.
fn sample<'a>(picture: El<'a>, name: String, about: &'a str, width: f32, on: bool, message: Message) -> El<'a> {
    let ring = if on { theme::accent() } else { theme::tint(0.12) };
    let ringed = container(picture).padding(2).style(move |_| container::Style { border: iced::Border { color: ring, width: 2.0, radius: 10.0.into() }, ..Default::default() });
    let mut words = column![one_line(name, 12.0).weight(if on { Weight::Semibold } else { Weight::Normal })].align_x(Center).width(Fill);
    if !about.is_empty() {
        words = words.push(quiet(about, 11.0));
    }
    button(column![ringed, words].spacing(5)).width(width).padding(3).style(|_, _| button::Style { text_color: theme::text(), ..Default::default() }).on_press(message).into()
}

// ── Appearance ────────────────────────────────────────────────────────────────

fn title_case(s: &str) -> String {
    s.split(' ').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

fn look(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let auto = c.theme_mode == "auto" && theme::has_system_theme();
    let themes = row(theme::AVAILABLE_PRESETS.iter().chain([&theme::OWN]).map(|name| {
        let [base, surface, words, accent] = theme::preview(name);
        let on = !auto && c.theme_preset == *name;
        let bar = |color, w: f32| container(space()).width(w).height(5).style(theme::fill(color, 3.0));
        let sample = container(row![container(space()).width(24).height(32).style(theme::fill(surface, 4.0)), column![bar(words, 46.0), bar(theme::with_alpha(words, 0.5), 32.0), bar(accent, 40.0)].spacing(5)].spacing(8).align_y(Center))
            .center_x(Fill)
            .center_y(56)
            .style(theme::fill(base, 8.0));
        let label = if *name == theme::OWN { "Your own".into() } else { title_case(name) };
        self::sample(sample.into(), label, "", 118.0, on, Message::Set(Set::Preset(name.to_string())))
    }))
    .spacing(8)
    .wrap();

    const ACCENTS: [&str; 10] = ["#ff4e6a", "#ff7a45", "#f5b83d", "#5fd068", "#2fc6b0", "#3ea6ff", "#6f8cff", "#a97bff", "#f07ad8", "#e8e8ee"];
    let accents = row![chip("Theme's own", c.accent == "theme", Message::Set(Set::Accent("theme".into()))), chip("From the cover", c.accent == "cover", Message::Set(Set::Accent("cover".into())))]
        .extend(ACCENTS.map(|a| dot(theme::parse_color_str(a).unwrap_or(Color::WHITE), c.accent == a, Message::Set(Set::Accent(a.into())))))
        .push(color(app, ColorOf::Accent))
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
        "color" => back.push(item("Colour", "", color(app, ColorOf::Background))),
        "gradient" => {
            back.push(item("From, to", "", row![color(app, ColorOf::GradientFrom), color(app, ColorOf::GradientTo)].spacing(16)));
            back.push(item("Direction", "", slide(0.0..=360.0, 5.0, c.background_gradient_angle, format!("{:.0}°", c.background_gradient_angle), Set::GradientAngle)));
        }
        "image" => back.push(item("Picture", "", row![line("Path to a picture", &c.background_image, Set::BackgroundImage).width(260), labelled(icons::IMAGE, "Browse", theme::secondary, Message::PickBackground)].spacing(8).align_y(Center))),
        _ => {}
    }
    if matches!(c.background_kind.as_str(), "album" | "image") {
        let shown = if c.background_dim == 0.0 { "Auto".into() } else { format!("{:.0}%", c.background_dim * 100.0) };
        back.push(item("Quieter picture", "Auto covers it with the theme's colour only as much as reading needs.", slide(0.0..=0.95, 0.05, c.background_dim, shown, Set::Dim)));
    }
    if c.background_kind == "album" {
        back.push(item("Moving colours", "The cover's colours flow slowly on the Now Playing page while music plays.", switch(c.background_moves, Set::BackgroundMoves)));
    }
    if c.background_kind != "none" {
        back.push(item("See-through panels", "The background shines through the panels.", switch(c.use_glassmorphism, Set::Glass)));
    }

    let mut theme = vec![wide("Colours", "", themes), wide("Accent", "The colour of buttons and of what is playing.", accents)];
    if theme::has_system_theme() {
        theme.insert(1, item("Follow the system's theme", "Uses your Omarchy theme and changes along with it.", switch(auto, Set::FollowSystem)));
    }

    if c.theme_preset == theme::OWN && !auto {
        for (name, which) in [("Background", ColorOf::Base), ("Panels", ColorOf::Panels), ("Text", ColorOf::Text)] {
            let about = if which == ColorOf::Text { "It gets lighter or darker by itself if it couldn't be read." } else { "" };
            theme.insert(theme.len() - 1, item(name, about, color(app, which)));
        }
    }
    let made = row(LOOKS.iter().map(|look| {
        let [base, surface, accent] = look.colors.map(|c| theme::parse_color_str(c).unwrap_or(Color::BLACK));
        let round = |w: f32, h: f32, color, radius: f32| container(space()).width(w).height(h).style(theme::fill(color, radius));
        let picture = container(row![round(30.0, 40.0, surface, 5.0), round(40.0, 40.0, accent, 5.0), column![round(52.0, 6.0, theme::with_alpha(theme::on(base), 0.9), 3.0), round(36.0, 6.0, theme::with_alpha(theme::on(base), 0.45), 3.0), round(46.0, 6.0, accent, 3.0)].spacing(6)].spacing(9).align_y(Center));
        let put_on = look.put_on(c);
        sample(picture.center_x(Fill).center_y(64).style(theme::fill(base, 8.0)).into(), look.name.into(), look.about, 186.0, put_on == *c, Message::Set(Set::Look(Box::new(put_on))))
    }));
    let share = row![labelled(icons::CONTENT_COPY, "Copy my look", theme::secondary, Message::CopyLook), labelled(icons::DOWNLOAD, "Use a copied one", theme::secondary, Message::PasteLook)].spacing(8);

    column![
        group(app, "Looks", looks::PARTS, vec![
            wide("Ready-made", "Each one changes colours, layout and lyrics together. Go on from there as you like.", made.spacing(8).wrap()),
            item("Share", "Your look becomes a line of text that others can use.", share),
        ]),
        group(app, "Theme", &[Part::Theme], theme),
        group(app, "Background", &[Part::Background], back),
        group(app, "Shape and text", &[Part::Shape], vec![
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
    let button_name = |id: &str| match id {
        "video" => "Video",
        "lyrics" => "Lyrics",
        "queue" => "Up next",
        "mini" => "Mini player",
        _ => "Output, equaliser and sleep timer",
    };
    let mut home_items = vec![
        item("Greeting", "", line("Good evening", &c.greeting, Set::Greeting).width(240)),
        item("Size of covers", "Here and for artists, albums and genres.", slide(100.0..=280.0, 10.0, c.card_size, format!("{:.0} px", c.card_size), Set::CardSize)),
    ];
    home_items.extend(rows(app, Row::Home, home::section_name));
    home_items.push(item("Made for you", "Mixes of your own songs. They change every day.", switch(c.mixes, Set::Mixes)));
    home_items.push(item("New for you", "Songs from YouTube that go with the ones you play most. They change every day.", switch(c.discover, Set::Discover)));

    let cols = persist::get(|db| db.table_columns.clone());
    let columns = row(TableColumn::all().iter().map(|&t| chip(if t == TableColumn::TrackNumber { "Number" } else { t.label() }, cols.contains(&t), Message::ToggleColumn(t)))).spacing(6).wrap();

    column![
        group(app, "Window", &[Part::Window, Part::Habits], vec![
            item("Sidebar", "In a narrow window it shrinks to icons by itself.", choices(&c.sidebar, &[("full", "Full"), ("icons", "Icons"), ("hidden", "Hidden")], |k| Set::Sidebar(k.into()))),
            item("Player bar", "", choices(on_off(c.player_position == "top"), &[("a", "Bottom"), ("b", "Top")], |k| Set::PlayerTop(k == "b"))),
            item("Progress bar", "", choices(on_off(c.progress_style == "edge"), &[("a", "Under the buttons"), ("b", "Along the edge")], |k| Set::EdgeProgress(k == "b"))),
            item("Lyrics panel", "Drag its edge to resize it.", choices(on_off(c.panel_side == "left"), &[("a", "Right"), ("b", "Left")], |k| Set::PanelLeft(k == "b"))),
            item("Start with", "", choices(&c.start_page, &[("home", "Home"), ("songs", "Songs"), ("liked", "Liked songs"), ("last", "Where I was")], |p| Set::StartPage(p.into()))),
            item("Closing the window", "The icon beside the clock brings it back, and so does starting the player again.", choices(on_off(c.close_hides), &[("a", "Quits"), ("b", "Keeps playing")], |k| Set::CloseHides(k == "b"))),
            item("Mini player", "The small window.", choices(on_off(c.mini_on_top), &[("a", "Like any window"), ("b", "Above the others")], |k| Set::MiniOnTop(k == "b"))),
            item("Animations", "Parts of the window and the lyrics glide to their place.", switch(c.animations, Set::Animations)),
        ]),
        group(app, "In the sidebar", &[Part::Sidebar], rows(app, Row::Sidebar, |id| sidebar::entry_of(id).map_or("", |e| e.2))),
        group(app, "Buttons in the player bar", &[Part::Buttons], rows(app, Row::Buttons, button_name)),
        group(app, "Player", &[Part::Player], vec![
            item("Visualiser", "Moves with the music, on the Now Playing page.", switch(c.show_visualizer, Set::Visualizer)),
            item("Also in the player bar", "Softly, behind the buttons. Everything redraws 60 times a second for it.", switch(c.visualizer_in_bar, Set::VisualizerInBar)),
            item("Visualiser style", "", choices(&c.spectrum_style, &[("mirrored", "Mirrored"), ("bottom", "Bars"), ("dots", "Dots"), ("line", "Line")], |k| Set::SpectrumStyle(k.into()))),
            item("Visualiser colours", "", choices(&c.spectrum_colors, &[("accent", "Accent"), ("rainbow", "Rainbow")], |k| Set::SpectrumColors(k.into()))),
            item("Cover", "On the Now Playing page. The record turns while the music plays.", choices(&c.cover_shape, &[("corners", "Square"), ("circle", "Round"), ("record", "Record")], |k| Set::CoverShape(k.into()))),
            item("Cover size", "If there is room.", slide(160.0..=640.0, 10.0, c.cover_size, format!("{:.0} px", c.cover_size), Set::CoverSize)),
        ]),
        group(app, "Song lists", &[Part::Lists], vec![
            item("Tidy names", "Shows songs from YouTube as title and artist, without “Official MV” and channel names. Your files don't change.", switch(c.clean_titles, Set::CleanTitles)),
            item("Play with", "", choices(on_off(c.click_plays), &[("a", "Double click"), ("b", "One click")], |k| Set::ClickPlays(k == "b"))),
            wide("Columns", "Right-click the column names in a list to put them in another order.", columns),
        ]),
        group(app, "Home page", &[Part::Home], home_items),
    ]
}

// ── Sound ─────────────────────────────────────────────────────────────────────

fn sound(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let outputs = std::iter::once(Output(String::new(), "The system's usual one".into())).chain(app.outputs.iter().map(|(id, name)| Output(id.clone(), name.clone()))).collect::<Vec<_>>();
    // One that isn't plugged in now is still the chosen one.
    let chosen = outputs.iter().find(|o| o.0 == c.output).cloned().unwrap_or_else(|| Output(c.output.clone(), "Not connected".into()));
    let speeds = [0.5, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0].map(|v: f32| chip(if v == 1.0 { "Normal".to_string() } else { format!("{v}×") }, (c.speed - v).abs() < 0.001, Message::Set(Set::Speed(v))));
    let seconds = |s: f32| if s == 0.0 { "Off".to_string() } else { format!("{s:.0} s") };

    let bands = std::array::from_fn::<f32, { dsp::BANDS }, _>(|i| c.equalizer_bands.get(i).copied().unwrap_or(0.0));
    let presets = row(dsp::PRESETS.iter().map(|(name, all)| chip(*name, bands == *all, Message::Set(Set::Bands(*all))))).spacing(6).wrap();
    let sliders = row(bands.iter().zip(dsp::BAND_HZ).enumerate().map(|(i, (db, hz))| {
        let name = if hz >= 1000.0 { format!("{:.0}k", hz / 1000.0) } else { format!("{hz:.0}") };
        column![
            quiet(if *db == 0.0 { "0".into() } else { format!("{db:+.0}") }, 12.0),
            vertical_slider(-12.0..=12.0, *db, move |v| Message::Set(Set::Band(i, v))).step(1.0f32).default(0.0f32).height(130).style(theme::vertical_slider),
            quiet(name, 12.0)
        ]
        .spacing(6)
        .width(Fill)
        .align_x(Center)
        .into()
    }));
    let mut equaliser = vec![item("Equaliser", "Makes some pitches louder or quieter. It never distorts.", switch(c.equalizer, Set::Equalizer))];
    if c.equalizer {
        equaliser.push(wide("Presets", "", presets));
        equaliser.push(container(sliders).padding([14, 0]).into());
    }
    column![
        group(app, "Sound", &[Part::Sound], vec![
            item("Play on", "Only this player: other programs keep their output.", pick(outputs, Some(chosen), |o: Output| Set::Output(o.0))),
            item("Songs flow into each other", "The end of a song fades into the next one. When it is off, songs follow without any gap. Songs of one album are never mixed.", slide(0.0..=12.0, 1.0, c.crossfade, seconds(c.crossfade), Set::Crossfade)),
            item("Same loudness", "No more reaching for the volume between a quiet song and a loud one. Each song is measured once, on this computer.", choices(&c.loudness, &[("off", "Off"), ("quiet", "Quiet"), ("normal", "Normal"), ("loud", "Loud")], |l| Set::Loudness(l.into()))),
            wide("Speed", "The pitch goes along with it: slower and deeper, or faster and higher.", row(speeds).spacing(6).wrap()),
        ]),
        group(app, "Equaliser", &[Part::Equalizer], equaliser),
        group(app, "Playback", &[Part::Playback], vec![
            item("Shuffle", "Fair: every song once, artists spread out, and what you heard lately comes later. Random: pure chance.", choices(&c.shuffle_style, &[("fair", "Fair"), ("random", "Random")], |s| Set::ShuffleStyle(s.into()))),
            item("When the queue is over", "", choices(&c.when_over, &[("stop", "Stop"), ("more", "Go on with similar songs")], |w| Set::WhenOver(w.into()))),
            item("Carry on where I left off", "The queue and the moment in the song are there again at the next start.", switch(c.carry_on, Set::CarryOn)),
            item("Remember what I listen to", "For “Your listening”: which song, when and for how long. It stays on this computer.", switch(c.keep_history, Set::KeepHistory)),
            item("Arrow keys jump by", "", choices(&c.seek_step.to_string(), &[("5", "5 s"), ("10", "10 s"), ("15", "15 s"), ("30", "30 s")], |n| Set::SeekStep(n.parse().unwrap_or(5)))),
            item("Tell me when a song starts", "A notification with its name.", switch(c.notifications, Set::Notifications)),
            item("Keyboard shortcuts", "", labelled(icons::KEYBOARD, "Show and change", theme::secondary, Message::OpenDialog(Dialog::Shortcuts(KeyEditor::default())))),
        ]),
    ]
}

/// A sound output: what the system calls it, and its name for people.
#[derive(Clone, PartialEq)]
struct Output(String, String);

impl std::fmt::Display for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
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
            Reader::Letters => "Pronunciation, made on this computer".into(),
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

    const SAME: &str = "The same as everywhere";
    let fonts = std::iter::once(SAME.to_string()).chain(app.fonts.iter().cloned()).collect();
    let font = if c.lyrics_font.is_empty() { SAME.to_string() } else { c.lyrics_font.clone() };
    column![
        group(app, "Lyrics", &[Part::Lyrics], vec![
            item("Look for lyrics online", "On LRCLIB, a free collection, which is sent the song's name, artist and length, and in YouTube's captions.", switch(c.lyrics_online, Set::LyricsOnline)),
        ]),
        group(app, "How they look", &[Part::LyricsLook], vec![
            item("Text size", "", slide(14.0..=40.0, 1.0, c.lyrics_size, format!("{:.0} px", c.lyrics_size), Set::LyricsSize)),
            item("Alignment", "", choices(&c.lyrics_align, &[("left", "Left"), ("center", "Centre")], |k| Set::LyricsAlign(k.into()))),
            item("Font", "Japanese, Chinese and Korean keep the one with their own characters.", pick(fonts, Some(font), |f| Set::LyricsFont(if f == SAME { String::new() } else { f }))),
            item("Thickness", "", choices(&c.lyrics_weight, &[("normal", "Thin"), ("medium", "Medium"), ("bold", "Bold")], |w| Set::LyricsWeight(w.into()))),
            item("Colour", "", row![chip("Automatic", c.lyrics_color.is_empty(), Message::Set(Set::Color(ColorOf::Lyrics, String::new()))), color(app, ColorOf::Lyrics)].spacing(8).align_y(Center)),
        ]),
        group(app, "Under and over each line", &[Part::LyricsExtras], vec![
            item("Translation", "Made by Google Translate: while this is on, the lyrics you open are sent there.", extra(Want::Translation)),
            item("Translate to", "", pick(targets, Some(Language(c.translate_to.clone())), |l: Language| Set::TranslateTo(l.0))),
            item("Pronunciation", "In Latin letters: romaji, pinyin, romaja and so on. For Arabic, Hebrew and the languages of India, Google Translate is asked.", extra(Want::Pronunciation)),
            item("Furigana", "Over the kanji of Japanese songs.", extra(Want::Furigana)),
            item("Pinyin above", "Over the characters of Chinese songs.", extra(Want::PinyinAbove)),
        ]),
        group(app, "Languages of your songs", &[], languages),
    ]
}

// ── Video ─────────────────────────────────────────────────────────────────────

fn video(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let qualities: [(u32, &str); 9] = [(0, "Auto"), (240, "240p"), (360, "360p"), (480, "480p"), (720, "720p"), (1080, "1080p"), (1440, "1440p"), (2160, "4K"), (4320, "8K")];
    column![group(app, "Video", &[Part::Video], vec![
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
    lib.push(item("Songs you have twice", "The same title by the same artist, or of the same length. You choose what goes.", labelled(icons::CONTENT_COPY, "Look for them", theme::secondary, Message::Go(Page::Twice))));
    if hidden > 0 {
        lib.push(item("Hidden artists and albums", hidden.to_string(), labelled(icons::VISIBILITY, "Show all", theme::secondary, Message::Unhide)));
    }
    let deleted = crate::catalog::deleted();
    if !deleted.is_empty() {
        lib.push(item("Deleted albums and genres", deleted.join(", "), labelled(icons::HISTORY, "Bring back", theme::secondary, Message::BringBackDeleted)));
    }
    lib.push(item(
        "Look up albums, genres and pictures of artists",
        "Sends the names of your songs and artists to Apple's music catalogue and YouTube. Your files don't change, and what you type in yourself stays.",
        switch(c.look_up, Set::LookUp),
    ));
    let mut adding = vec![item("Format", "M4A is what YouTube itself has: nothing is lost by converting it, and songs arrive sooner.", choices(&c.yt_dlp_format, &formats, |f| Set::DownloadFormat(f.into())))];
    if c.yt_dlp_format == "mp3" {
        adding.push(item("Quality", "In kilobits per second.", choices(&c.yt_dlp_quality, &qualities, |q| Set::DownloadQuality(q.into()))));
    }
    column![
        group(app, "Library", &[Part::Library], lib),
        group(app, "Adding from YouTube", &[Part::Downloads], adding),
        group(app, "Backup", &[], vec![item(
            "Everything in one file",
            "Playlists, likes, play counts, your own pictures and lyrics, what you listened to and all settings: to keep it safe, or to go on with it on another computer. Your songs are in the music folder.",
            row![labelled(icons::SAVE, "Save", theme::secondary, Message::Backup), labelled(icons::HISTORY, "Bring back", theme::secondary, Message::Restore)].spacing(8),
        )]),
        group(app, "Coming from another player", &[], vec![item(
            "Your playlists",
            "Open the files it gives you. Spotify: exportify.app, or “Download your data” in your account. Apple Music: File › Library › Export Playlist. Most others: tunemymusic.com or soundiiz.com. For a playlist on YouTube Music, paste its link under “Add music”.",
            labelled(icons::DOWNLOAD, "Open files…", theme::secondary, Message::Import),
        )]),
    ]
}

// ── Phone ─────────────────────────────────────────────────────────────────────

fn phone(app: &App) -> Groups<'_> {
    let (c, p) = (&app.cfg, &app.phone);
    let mut page = column![group(app, "Your music on your phone", &[Part::Phone], vec![
        item(
            "The player as an app on your phone",
            "Your library, playlists, lyrics and YouTube on an iPhone or Android phone, with nothing to install. The phone plays by itself, or steers this computer. This computer has to be on, except for songs you keep on the phone.",
            switch(c.phone, Set::Phone),
        ),
        item(
            "In the home network too",
            "Without this, the phone needs Tailscale (free), which also works away from home. Turn it on only in networks you trust: the music isn't encrypted on its way.",
            switch(c.phone_wifi, Set::PhoneWifi),
        ),
    ])];
    if let Some(e) = &p.error {
        page = page.push(quiet(e, 13.0));
    }
    let Some(qr) = p.qr.as_ref().filter(|_| c.phone) else {
        if c.phone && p.error.is_none() {
            page = page.push(quiet("There is no way to this computer yet. Turn on “In the home network too”, or install Tailscale here and on the phone (tailscale.com) and open this page again.", 13.0));
        }
        return page;
    };
    let step = |n: &'static str, words: String| row![text(n).size(14).font(icons::ui(Weight::Bold)).color(theme::accent()).width(14), text(words).size(14).width(Fill)].spacing(8);
    let address = p.links.get(p.link).map_or("", |l| l.trim_start_matches("http://"));
    let code = format!("{} {}", &p.code[..3], &p.code[3..]);
    let more = p.links.iter().enumerate().map(|(i, l)| chip(l.split_once("://").map_or(l.as_str(), |(_, l)| l), i == p.link, Message::PhoneLink(i)));
    let steps = column![
        step("1", "Point the phone's camera at the picture and open the link.".into()),
        step("2", "To have it like any other app: on an iPhone tap Share in Safari, then “Add to Home Screen”; on Android choose “Add to Home screen” in the browser's menu.".into()),
        step("", format!("Without a camera: open {address} on the phone and type the code {code} within ten minutes.")),
        row(more).spacing(6).wrap(),
        labelled(icons::CONTENT_COPY, "Copy the link", theme::secondary, Message::CopyLink(p.address.clone())),
    ]
    .spacing(12);
    let picture = iced::widget::image(qr.clone()).width(190).height(190).border_radius(12.0);
    page = page.push(group(app, "Connect it", &[], vec![row![picture, steps.width(Fill)].spacing(24).padding([16, 0]).into()]));
    // Only secure pages may stay on a phone.
    if p.links.iter().any(|l| l.contains("//100.")) && !p.links.iter().any(|l| l.starts_with("https")) {
        let command = format!("{}tailscale serve --bg {}", if cfg!(target_os = "linux") { "sudo " } else { "" }, c.phone_port);
        page = page.push(group(app, "Without a connection", &[], vec![item(
            "Let it open anywhere",
            format!("Songs kept on the phone play without a connection, but browsers let the app itself open only over https. With Tailscale, run this once in a terminal, then come back here for the new link:\n{command}"),
            labelled(icons::CONTENT_COPY, "Copy", theme::secondary, Message::CopyLink(command.clone())),
        )]));
    }
    page
}

fn bot(app: &App) -> Groups<'_> {
    let c = &app.cfg;
    let mut shown = vec![item("Show what you listen to", "Friends see the song, its cover and how far it is, as with Spotify.", switch(c.discord, Set::Discord))];
    if c.discord {
        let page = icon_button(icons::OPEN_IN_NEW, 18.0, "Open discord.com/developers", Some(Message::OpenLink("https://discord.com/developers/applications")));
        shown.push(item(
            "Application ID",
            match crate::discord::state() {
                s if s.is_empty() => "Discord only shows songs under the name of an “application”. Make one on its developer page: New Application, the name that friends should read, then paste its Application ID here.".to_string(),
                s => s,
            },
            row![line("Numbers only", &c.discord_app, Set::DiscordApp).width(240), page].spacing(6).align_y(Center),
        ));
    }
    column![
        group(app, "Your Discord profile", &[Part::Discord], shown),
        group(app, "Discord bot", &[Part::Bot], vec![
            item("The bot's data folder", "Where YoutubeMusicDiscordBot keeps its queue.", line("Folder", &c.bot_data_dir, Set::BotDir).width(300)),
            item("Get its queue as a playlist", "", labelled(icons::SMART_TOY, "Get", theme::secondary, Message::GetFromBot)),
        ]),
        group(app, "About", &[Part::About], vec![
            item(crate::app::APP_NAME, format!("Version {}. Free software (MIT), built on lavanda.", env!("CARGO_PKG_VERSION")), space()),
            item("Tell me about new versions", "Asks GitHub once a day. Nothing is installed by itself.", switch(c.updates, Set::Updates)),
            item("Thanks to", "LRCLIB for the lyrics, yt-dlp and FFmpeg for YouTube, MeCab for Japanese, the phrase-pinyin-data and OpenCC projects for Chinese, and Inter and Material Symbols for the look.", space()),
        ]),
    ]
}

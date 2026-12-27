//! The bar with the playing song and its controls.

use iced::font::Weight;
use iced::widget::{button, column, container, mouse_area, row, slider, space, stack};
use iced::{mouse, Alignment, Center, Color, Fill, Length};

use super::{cover, hint, icon_button, keyed, none, one_line, placeholder, quiet, toggle_button, El};
use crate::app::{App, Menu, Message, Page, Panel, Repeat};
use crate::ui::{icons, theme};
use crate::ui::widgets::{Bars, SeekBar};

pub fn view(app: &App) -> El<'_> {
    let width = app.window.width;
    // Between under the buttons (0) and along the edge (1), one fades into the other.
    let edge = app.glide.now.edge;
    let now_playing = app.glide.now.now_playing;
    let height = app.glide.now.bar_height();
    let duration = app.current.as_ref().map(|s| s.track.duration).unwrap_or_default();
    let seek = || SeekBar::new(app.clock.clone(), duration);

    let side = Length::FillPortion(3);
    let under: El<'_> = if edge < 1.0 {
        container(seek().opacity(1.0 - edge)).padding(iced::Padding::ZERO.top(4)).height(22.0 * (1.0 - edge)).into()
    } else {
        none()
    };
    let middle = column![controls(app, false), under].align_x(Center).width(Length::FillPortion(4));
    let bar = row![container(song(app)).width(side), middle, container(extras(app, width > 1000.0)).width(side).align_x(Alignment::End)]
        .spacing(16)
        .padding([0, 14])
        .height(Fill)
        .align_y(Center);

    // The visualiser moves softly behind the controls. (Now Playing has its own.)
    let bars: El<'_> = if app.cfg.visualizer_in_bar && now_playing < 1.0 && app.current.is_some() {
        let bars = Bars::new(app.live.clone(), app.clock.clone(), &app.cfg, height - 12.0).opacity(0.25 * (1.0 - now_playing));
        // Up from the bottom edge, or around the middle.
        let top = if app.cfg.spectrum_style == "mirrored" { 6 } else { 12 };
        container(bars).padding(iced::Padding::from([0.0, theme::corner_radius()]).top(top)).into()
    } else {
        none()
    };
    let panel = container(stack![bars, bar].width(Fill).height(Fill)).height(height).width(Fill).clip(true).style(theme::panel(app.glass()));
    // Over the panel: its handle sticks out.
    let line = if edge > 0.0 { seek().along_edge().opacity(edge).into() } else { none() };
    stack![panel, line].into()
}

/// Cover, title and artist, and the like button.
fn song(app: &App) -> El<'_> {
    let Some(song) = &app.current else {
        return row![placeholder(icons::MUSIC_NOTE, 56.0, theme::small_radius()), quiet("Nothing playing", 14.0)].spacing(14).align_y(Center).into();
    };
    let path = song.path().to_path_buf();
    let names = column![
        one_line(song.title.clone(), 14.0).weight(Weight::Semibold),
        mouse_area(quiet(song.artist.clone(), 12.5)).interaction(mouse::Interaction::Pointer).on_press(Message::Go(Page::Artist(song.artist.clone()))),
    ]
    .spacing(1)
    .width(Length::Shrink);
    let picture = hint(
        button(cover(app, song.path(), 56.0, theme::small_radius())).padding(0).style(theme::ghost).on_press(Message::ToggleNowPlaying),
        keyed(app, if app.now_open { "Back to the library" } else { "Now playing" }, "now_playing"),
    );
    let liked = app.is_liked(&path);
    let like = if liked { "Unlike" } else if crate::stream::is_guest(&path) && app.own(&path).is_none() { "Add to your music and like" } else { "Like" };
    mouse_area(
        row![
            picture,
            container(names).max_width((app.window.width * 0.3 - 130.0).max(60.0)),
            toggle_button(icons::FAVORITE, 18.0, liked, &keyed(app, like, "like"), Message::Like(vec![path.clone()])),
        ]
        .spacing(12)
        .align_y(Center),
    )
    .on_right_press(Message::OpenMenu(Menu::Songs(vec![path])))
    .into()
}

/// Shuffle, previous, play, next, repeat. White when drawn `on_video`.
pub fn controls(app: &App, on_video: bool) -> El<'_> {
    let playing = app.is_playing();
    let color = |on: bool| match (on, on_video) {
        (true, _) => theme::accent(),
        (false, true) => Color::WHITE,
        (false, false) => theme::subtext(),
    };
    let strong = if on_video { Color::WHITE } else { theme::text() };
    let glyph = if app.waiting { icons::SCHEDULE } else if playing { icons::PAUSE } else { icons::PLAY_ARROW };
    let play = button(icons::filled(glyph, 24.0)).padding(8).on_press(Message::PlayPause);
    let play = if on_video {
        play.style(|_, _| button::Style { background: Some(Color::WHITE.into()), text_color: Color::BLACK, border: iced::border::rounded(999), ..Default::default() })
    } else {
        play.style(theme::play)
    };
    let skip = |glyph, says: String, message| hint(button(icons::filled(glyph, 24.0).color(strong)).padding(7).style(theme::ghost).on_press_maybe((!app.queue.is_empty()).then_some(message)), says);
    let toggle = |glyph, on: bool, says: String, message| hint(button(icons::filled(glyph, 18.0).color(color(on))).padding(7).style(theme::ghost).on_press(message), says);
    let (repeat, says) = match app.queue.repeat {
        Repeat::Off => (icons::REPEAT, "Repeat: off"),
        Repeat::All => (icons::REPEAT, "Repeat: all songs"),
        Repeat::One => (icons::REPEAT_ONE, "Repeat: this song"),
    };
    let next = match app.queue.after(false).filter(|_| app.queue.songs.len() > 1) {
        Some(i) => format!("Next: {}", app.queue.songs[i].title),
        None => "Next".into(),
    };
    row![
        toggle(icons::SHUFFLE, app.queue.shuffle, keyed(app, if app.queue.shuffle { "Shuffle: on" } else { "Shuffle: off" }, "shuffle"), Message::Shuffle),
        skip(icons::SKIP_PREVIOUS, keyed(app, "Previous", "previous"), Message::Previous),
        hint(play, keyed(app, if app.waiting { "On its way from YouTube. Stop" } else if playing { "Pause" } else { "Play" }, "play")),
        skip(icons::SKIP_NEXT, keyed(app, &next, "next"), Message::Next),
        toggle(repeat, app.queue.repeat != Repeat::Off, keyed(app, says, "repeat"), Message::CycleRepeat),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

fn extras(app: &App, wide: bool) -> El<'_> {
    let panel = |glyph, says: String, p| match app.current {
        Some(_) => toggle_button(glyph, 20.0, app.panel == Some(p), &says, Message::ShowPanel(p)),
        None => icon_button(glyph, 20.0, &says, None),
    };
    let loudness = if app.volume == 0.0 {
        icons::VOLUME_OFF
    } else if app.volume < 0.5 {
        icons::VOLUME_DOWN
    } else {
        icons::VOLUME_UP
    };
    let volume = icon_button(loudness, 20.0, &keyed(app, &format!("Volume {:.0}%. Mute", app.volume * 100.0), "mute"), Some(Message::Mute));
    let level: El<'_> = if wide {
        slider(0.0..=1.0, app.volume, Message::Volume).step(0.01f32).on_release(Message::SaveState).width(96).style(theme::slider).into()
    } else {
        none()
    };
    let buttons = app.cfg.bar_buttons.iter().map(|id| match id.as_str() {
        "video" => match app.video_reason() {
            None => toggle_button(icons::SMART_DISPLAY, 20.0, app.video_on && app.now_open, &keyed(app, "Watch the video", "video"), Message::ShowVideo(!(app.video_on && app.now_open))),
            Some(why) => icon_button(icons::SMART_DISPLAY, 20.0, why, None),
        },
        "lyrics" => panel(icons::LYRICS, keyed(app, "Lyrics", "lyrics"), Panel::Lyrics),
        "queue" => panel(icons::QUEUE_MUSIC, keyed(app, "Up next", "queue"), Panel::Queue),
        "mini" => icon_button(icons::PICTURE_IN_PICTURE_ALT, 20.0, &keyed(app, "Mini player", "mini"), app.current.is_some().then_some(Message::Mini)),
        "sound" => toggle_button(icons::SPEAKER, 20.0, app.sleep.is_some() || !app.cfg.output.is_empty(), &keyed(app, "Output, equaliser and sleep timer", "sound"), Message::OpenMenu(Menu::Sound)),
        _ => none(),
    });
    row![
        row(buttons).spacing(2),
        mouse_area(row![volume, level].spacing(4).align_y(Center)).on_scroll(|d| {
            let up = match d {
                mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } => y > 0.0,
            };
            Message::VolumeBy(if up { 0.05 } else { -0.05 })
        }),
        space().width(2),
        icon_button(if app.now_open { icons::KEYBOARD_ARROW_DOWN } else { icons::KEYBOARD_ARROW_UP }, 22.0, &keyed(app, "Now playing", "now_playing"), app.current.is_some().then_some(Message::ToggleNowPlaying)),
    ]
    .spacing(2)
    .align_y(Center)
    .into()
}

//! The bar with the playing song and its controls.

use iced::font::Weight;
use iced::widget::{button, column, container, mouse_area, row, slider, space, stack};
use iced::{mouse, Alignment, Center, Color, Fill, Length};

use super::{cover, hint, icon_button, none, one_line, placeholder, quiet, toggle_button, El};
use crate::app::{App, Menu, Message, Page, Panel, Repeat};
use crate::ui::{icons, theme};
use crate::ui::widgets::{Bars, SeekBar};

pub fn view(app: &App) -> El<'_> {
    let width = app.window.width;
    let edge = app.cfg.progress_style == "edge";
    let height = if edge { 72.0 } else { 88.0 };
    let duration = app.current.as_ref().map(|s| s.track.duration).unwrap_or_default();
    let seek = |labels| SeekBar::new(app.clock.clone(), duration, labels);

    let side = Length::FillPortion(3);
    let middle: El<'_> = if edge {
        column![controls(app, false)].align_x(Center).width(Length::FillPortion(4)).into()
    } else {
        column![controls(app, false), seek(true)].spacing(4).align_x(Center).width(Length::FillPortion(4)).into()
    };
    let bar = row![container(song(app)).width(side), middle, container(extras(app, width > 1000.0)).width(side).align_x(Alignment::End)]
        .spacing(16)
        .padding([0, 14])
        .height(Fill)
        .align_y(Center);

    // The visualiser moves softly behind the controls.
    let bars: El<'_> = if app.cfg.visualizer_in_bar && !app.now_open && app.current.is_some() {
        container(Bars::new(app.live.clone(), app.clock.clone(), false, height - 12.0).opacity(0.2)).padding(iced::Padding::from([0.0, theme::corner_radius()]).top(12)).into()
    } else {
        none()
    };
    let edge_bar: El<'_> = if edge { container(seek(false)).padding([0, 12]).height(Fill).align_y(Alignment::Start).into() } else { none() };
    container(stack![bars, bar, edge_bar].width(Fill).height(Fill)).height(height).width(Fill).clip(true).style(theme::panel(app.glass())).into()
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
        if app.now_open { "Back to the library (T)" } else { "Now playing (T)" },
    );
    let liked = app.is_liked(&path);
    mouse_area(
        row![
            picture,
            container(names).max_width((app.window.width * 0.3 - 130.0).max(60.0)),
            toggle_button(icons::FAVORITE, 18.0, liked, if liked { "Unlike (L)" } else { "Like (L)" }, Message::Like(vec![path.clone()])),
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
    let play = button(icons::filled(if playing { icons::PAUSE } else { icons::PLAY_ARROW }, 24.0)).padding(8).on_press(Message::PlayPause);
    let play = if on_video {
        play.style(|_, _| button::Style { background: Some(Color::WHITE.into()), text_color: Color::BLACK, border: iced::border::rounded(999), ..Default::default() })
    } else {
        play.style(theme::play)
    };
    let skip = |glyph, says, message| hint(button(icons::filled(glyph, 24.0).color(strong)).padding(7).style(theme::ghost).on_press_maybe((!app.queue.is_empty()).then_some(message)), says);
    let toggle = |glyph, on: bool, says, message| hint(button(icons::filled(glyph, 18.0).color(color(on))).padding(7).style(theme::ghost).on_press(message), says);
    let (repeat, says) = match app.repeat {
        Repeat::Off => (icons::REPEAT, "Repeat: off (R)"),
        Repeat::All => (icons::REPEAT, "Repeat: all songs (R)"),
        Repeat::One => (icons::REPEAT_ONE, "Repeat: this song (R)"),
    };
    row![
        toggle(icons::SHUFFLE, app.shuffle, if app.shuffle { "Shuffle: on (S)" } else { "Shuffle: off (S)" }, Message::Shuffle),
        skip(icons::SKIP_PREVIOUS, "Previous (P)", Message::Previous),
        hint(play, if playing { "Pause (Space)" } else { "Play (Space)" }),
        skip(icons::SKIP_NEXT, "Next (N)", Message::Next),
        toggle(repeat, app.repeat != Repeat::Off, says, Message::CycleRepeat),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

fn extras(app: &App, wide: bool) -> El<'_> {
    let panel = |glyph, says, p| match app.current {
        Some(_) => toggle_button(glyph, 20.0, app.panel == Some(p), says, Message::ShowPanel(p)),
        None => icon_button(glyph, 20.0, says, None),
    };
    let loudness = if app.volume == 0.0 {
        icons::VOLUME_OFF
    } else if app.volume < 0.5 {
        icons::VOLUME_DOWN
    } else {
        icons::VOLUME_UP
    };
    let volume = icon_button(loudness, 20.0, &format!("Volume {:.0}% (M mutes)", app.volume * 100.0), Some(Message::Mute));
    let level: El<'_> = if wide {
        slider(0.0..=1.0, app.volume, Message::Volume).step(0.01f32).on_release(Message::SaveState).width(96).style(theme::slider).into()
    } else {
        none()
    };
    let video = match app.video_reason() {
        None => toggle_button(icons::SMART_DISPLAY, 20.0, app.video_on && app.now_open, "Watch the video (V)", Message::ShowVideo(!(app.video_on && app.now_open))),
        Some(why) => icon_button(icons::SMART_DISPLAY, 20.0, why, None),
    };
    row![
        video,
        panel(icons::LYRICS, "Lyrics (K)", Panel::Lyrics),
        panel(icons::QUEUE_MUSIC, "Up next (U)", Panel::Queue),
        mouse_area(row![volume, level].spacing(4).align_y(Center)).on_scroll(|d| {
            let up = match d {
                mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } => y > 0.0,
            };
            Message::VolumeBy(if up { 0.05 } else { -0.05 })
        }),
        space().width(2),
        icon_button(if app.now_open { icons::KEYBOARD_ARROW_DOWN } else { icons::KEYBOARD_ARROW_UP }, 22.0, "Now playing (T)", app.current.is_some().then_some(Message::ToggleNowPlaying)),
    ]
    .spacing(2)
    .align_y(Center)
    .into()
}

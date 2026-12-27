//! The small window: cover or video, song and buttons, and the lyrics under
//! them when it is tall enough.

use iced::font::Weight;
use iced::widget::{button, column, container, hover, image, mouse_area, row, space, stack};
use iced::{mouse, Alignment, Center, Color, ContentFit, Fill, Size};

use super::{hint, keyed, none, now, one_line, panel, placeholder, player_bar, quiet, El};
use crate::app::{App, Message, Set, SongRef, VideoState};
use crate::ui::widgets::SeekBar;
use crate::ui::{icons, theme};

/// Its size at first, with the lyrics, and at least.
pub const LOW: Size = Size::new(440.0, 148.0);
pub const TALL: Size = Size::new(380.0, 640.0);
pub const LEAST: Size = Size::new(330.0, 132.0);

/// Whether there is room for the lyrics.
pub fn has_lyrics(window: Size) -> bool {
    window.height >= window.width + 120.0
}

pub fn view(app: &App) -> El<'_> {
    let Some(song) = &app.current else {
        return container(row![quiet("Nothing playing", 14.0), tools(app, false)].spacing(12).align_y(Center)).center(Fill).into();
    };
    let body = if app.window.height < 240.0 { low(app, song) } else { tall(app, song) };
    // Without a title bar it is moved by all that isn't a button, and made
    // larger by its corner.
    let corner = mouse_area(space().width(18).height(18)).interaction(mouse::Interaction::ResizingDiagonallyDown).on_press(Message::MiniResize);
    stack![
        mouse_area(body).on_press(Message::MiniMove),
        container(corner).width(Fill).height(Fill).align_x(Alignment::End).align_y(Alignment::End),
    ]
    .into()
}

/// The cover beside the rest.
fn low<'a>(app: &'a App, song: &'a SongRef) -> El<'a> {
    let height = app.window.height;
    let width = if shows_video(app) { (height * app.video_aspect()).min(app.window.width * 0.5) } else { height };
    let names = column![one_line(song.title.clone(), 14.5).weight(Weight::Semibold), quiet(song.artist.clone(), 12.5)].width(Fill);
    let rest = column![
        row![names, tools(app, false)].spacing(6),
        space().height(Fill),
        SeekBar::new(app.clock.clone(), song.track.duration),
        container(player_bar::controls(app, false)).center_x(Fill),
    ]
    .spacing(4);
    row![picture(app, width, height), container(rest).padding(iced::Padding::from([10, 14]).right(10)).width(Fill).height(Fill).style(theme::fill(theme::with_alpha(theme::mantle(), 0.45), 0.0))].into()
}

/// The rest on the cover, and the lyrics under it.
fn tall<'a>(app: &'a App, song: &'a SongRef) -> El<'a> {
    let Size { width, height } = app.window;
    let (video, words) = (shows_video(app), has_lyrics(app.window));
    let picture_height = match (words, video) {
        (true, true) => width / app.video_aspect(),
        (true, false) => (height * 0.48).min(width),
        (false, _) => height,
    };
    let white = |s: String, size, alpha| one_line(s, size).color(theme::with_alpha(Color::WHITE, alpha));
    let shade = |up: bool| theme::gradient(theme::with_alpha(Color::BLACK, 0.8), theme::with_alpha(Color::BLACK, 0.0), if up { 180.0 } else { 0.0 });
    let foot = column![
        white(song.title.clone(), 17.0, 1.0).weight(Weight::Bold),
        white(song.artist.clone(), 13.0, 0.8),
        SeekBar::new(app.clock.clone(), song.track.duration).on_video(),
        container(player_bar::controls(app, true)).center_x(Fill),
    ]
    .spacing(4);
    let over = column![
        container(tools(app, true)).width(Fill).align_x(Alignment::End).padding([6, 6]).style(shade(true)),
        space().height(Fill),
        container(foot).width(Fill).padding(iced::Padding::from([14, 16]).top(48)).style(shade(false)),
    ];
    let art = picture(app, width, picture_height);
    // A video is left alone until the pointer comes.
    let top: El<'_> = if video { hover(art, over) } else { stack![art, over].into() };
    let top = container(top).width(width).height(picture_height);
    if words {
        column![top, container(panel::words(app, (app.cfg.lyrics_size * 0.7).clamp(15.0, 24.0))).width(Fill).height(Fill)].into()
    } else {
        top.into()
    }
}

/// (Its cover, if there is no video to be had.)
fn shows_video(app: &App) -> bool {
    app.shows_video() && app.now_open && !matches!(app.video, VideoState::Failed(_))
}

fn picture(app: &App, width: f32, height: f32) -> El<'_> {
    match &app.cover {
        _ if shows_video(app) => container(now::video(app, width, width / app.video_aspect(), 0.0)).center_x(width).center_y(height).style(theme::fill(Color::BLACK, 0.0)).into(),
        Some(c) => image(c.art.clone()).width(width).height(height).content_fit(ContentFit::Cover).into(),
        None => container(placeholder(icons::MUSIC_NOTE, width.min(height), 0.0)).center_x(width).center_y(height).into(),
    }
}

fn tools(app: &App, on_picture: bool) -> El<'_> {
    let tool = |glyph, on: bool, says: String, message| -> El<'_> {
        let color = if on { theme::accent() } else if on_picture { Color::WHITE } else { theme::subtext() };
        hint(button(icons::filled(glyph, 17.0).color(color)).padding(6).style(theme::ghost).on_press(message), says)
    };
    let on_top = app.cfg.mini_on_top;
    let video = shows_video(app);
    let watch = if app.video_reason().is_none() { tool(icons::SMART_DISPLAY, video, keyed(app, "Video", "video"), Message::ShowVideo(!video)) } else { none() };
    row![
        tool(icons::KEEP, on_top, "Stays above other windows".into(), Message::Set(Set::MiniOnTop(!on_top))),
        watch,
        tool(icons::LYRICS, has_lyrics(app.window), keyed(app, "Lyrics", "lyrics"), Message::MiniLyrics),
        tool(icons::OPEN_IN_FULL, false, keyed(app, "Whole window", "mini"), Message::Mini),
    ]
    .into()
}

//! The Now Playing page: a large cover or the music video, with the lyrics
//! beside it. Full screen, the video fills everything and the controls go
//! away until the pointer moves.

use iced::font::Weight;
use iced::widget::{button, column, container, image, mouse_area, row, shader, space, stack};
use iced::{mouse, Center, Color, ContentFit, Element, Fill, Point, Rectangle, Size};

use super::{framed, handle, hint, icon_button, keyed, labelled, none, one_line, panel, placeholder, player_bar, toggle_button, text, El};
use crate::app::{App, Drag, Menu, Message, Page, VideoState};
use crate::ui::widgets::placed::{Place, Placed};
use crate::ui::widgets::{record::Record, video::Video, Bars, SeekBar};
use crate::ui::theme::GAP;
use crate::ui::{icons, theme};

const TOP: f32 = 44.0;

/// Whether there is nothing but the video.
pub fn fills_the_window(app: &App) -> bool {
    app.fullscreen && app.shows_video() && matches!(app.video, VideoState::Ready(_))
}

/// All but the player bar under it.
pub fn view(app: &App) -> El<'_> {
    if fills_the_window(app) {
        return full(app);
    }
    let at = app.glide.now;
    let room = Size::new(app.window.width - 2.0 * GAP, app.window.height - TOP - at.bar_height() - 4.0 * GAP);
    // In a narrow window the lyrics go under the picture.
    let beside = app.window.width >= 860.0;
    let side = if beside {
        Size::new(app.panel_width.max(app.window.width * 0.36).min(app.window.width * 0.6), room.height)
    } else {
        Size::new(room.width, room.height - (room.height * 0.45).max(150.0) - GAP)
    };
    // The picture makes room as the panel comes in from the edge.
    let picture = if beside {
        Size::new((room.width - at.now_panel * (side.width + GAP)).round(), room.height)
    } else {
        Size::new(room.width, (room.height - at.now_panel * (side.height + GAP)).round())
    };
    let is_open = at.now_panel > 0.0;
    let parts = vec![
        top(app),
        container(stage(app, picture.width, picture.height)).center(Fill).into(),
        if is_open && beside { handle(Drag::Panel) } else { none() },
        if is_open { framed(app, panel::view(app, app.last_panel, true)) } else { none() },
    ];
    let places = move |_| {
        let place = |x, y, size| Place { at: Rectangle::new(Point::new(x, y), size), ..Place::default() };
        let y = TOP + GAP;
        let panel = if beside { place(picture.width + GAP, y, side) } else { place(0.0, y + picture.height + GAP, side) };
        vec![place(0.0, 0.0, Size::new(room.width, TOP)), place(0.0, y, picture), place(picture.width, y, Size::new(GAP, room.height)), panel]
    };
    Placed::new(parts, Fill, places).into()
}

fn top(app: &App) -> El<'_> {
    let reason = app.video_reason();
    let part = |label: &'static str, glyph, on: bool, message: Option<Message>| {
        button(row![icons::filled(glyph, 16.0), text(label).size(13).font(icons::ui(Weight::Semibold))].spacing(7).align_y(Center)).padding([6, 18]).style(if on { segment_on } else { segment_off }).on_press_maybe(message)
    };
    let song = part("Song", icons::MUSIC_NOTE, !app.shows_video(), Some(Message::ShowVideo(false)));
    let video: El<'_> = part("Video", icons::SMART_DISPLAY, app.shows_video(), reason.is_none().then_some(Message::ShowVideo(true))).into();
    let video = match reason {
        Some(why) => hint(video, why),
        None => mouse_area(video).on_enter(Message::VideoSoon).into(),
    };
    let switch = container(row![song, video].spacing(2)).padding(3).style(theme::fill(theme::tint(0.1), 999.0));
    let ready = app.shows_video() && matches!(app.video, VideoState::Ready(_));
    let tools = row![quality_button(app, ready, theme::secondary), icon_button(icons::FULLSCREEN, 20.0, &keyed(app, "Full screen", "fullscreen"), Some(Message::Fullscreen))].spacing(4).align_y(Center);
    let left = container(icon_button(icons::KEYBOARD_ARROW_DOWN, 24.0, "Back to the library (Esc)", Some(Message::ToggleNowPlaying))).width(Fill);
    row![left, switch, container(tools).width(Fill).align_x(iced::Alignment::End)].height(TOP).align_y(Center).into()
}

fn segment_on(_: &iced::Theme, _: button::Status) -> button::Style {
    button::Style { background: Some(theme::text().into()), text_color: theme::base(), border: iced::Border { radius: 999.0.into(), ..Default::default() }, ..Default::default() }
}

fn segment_off(t: &iced::Theme, status: button::Status) -> button::Style {
    theme::ghost(t, status)
}

fn quality_button(app: &App, ready: bool, style: fn(&iced::Theme, button::Status) -> button::Style) -> El<'_> {
    let (true, VideoState::Ready(info)) = (ready, &app.video) else { return none() };
    let label = crate::video::pick(&info.formats, app.cfg.video_quality, app.video_height()).map(|f| f.label()).unwrap_or_default();
    let label = if app.cfg.video_quality == 0 { format!("Auto · {label}") } else { label };
    let b = button(row![icons::icon(icons::TUNE, 16.0), text(label).size(13).font(icons::ui(Weight::Medium))].spacing(7).align_y(Center));
    hint(b.padding([6, 12]).style(style).on_press(Message::OpenMenu(Menu::Quality)), "Video quality")
}

/// The picture with the song's name under it, in `width` × `height`.
fn stage(app: &App, width: f32, height: f32) -> El<'_> {
    let Some(song) = &app.current else { return none() };
    let bars = app.cfg.show_visualizer && !app.shows_video() && height > 460.0;
    // With little height the names go beside the picture.
    let flat = height < 260.0;
    let room_h = if flat { height - 12.0 } else { height - 84.0 - if bars { 76.0 } else { 0.0 } };
    let radius = theme::corner_radius();

    let (picture, w): (El<'_>, f32) = if app.shows_video() {
        let aspect = app.video_aspect();
        let w = (width - if flat { 280.0 } else { 40.0 }).min(room_h * aspect).max(160.0);
        (video(app, w, w / aspect, radius), w)
    } else {
        let size = (width - 56.0).min(room_h).min(app.cfg.cover_size.max(120.0)).max(96.0);
        let radius = if app.cfg.cover_shape == "corners" { radius } else { size / 2.0 };
        let art: El<'_> = match &app.cover {
            _ if app.cfg.cover_shape == "record" => Record::new(app.cover.as_ref().map(|c| c.art.clone()), app.clock.clone(), size).into(),
            Some(c) => image(c.art.clone()).width(size).height(size).content_fit(ContentFit::Cover).border_radius(radius).into(),
            None => placeholder(icons::MUSIC_NOTE, size, radius),
        };
        let shadow = container(art).style(move |_| container::Style {
            border: iced::Border { radius: radius.into(), ..Default::default() },
            shadow: iced::Shadow { color: theme::with_alpha(Color::BLACK, 0.35), offset: iced::Vector::new(0.0, 10.0), blur_radius: 36.0 },
            ..Default::default()
        });
        (shadow.into(), size.max(260.0))
    };
    let w = if flat { 260.0 } else { w };
    let path = song.path().to_path_buf();
    let liked = app.is_liked(&path);
    // Right on the background picture, so not the quiet colour.
    let artist = mouse_area(one_line(song.artist.clone(), 15.0).color(theme::with_alpha(theme::text(), 0.78))).interaction(mouse::Interaction::Pointer).on_press(Message::Go(Page::Artist(song.artist.clone())));
    let names = row![
        column![one_line(song.title.clone(), 21.0).weight(Weight::Bold), artist].width(Fill),
        toggle_button(icons::FAVORITE, 22.0, liked, &keyed(app, if liked { "Unlike" } else { "Like" }, "like"), Message::Like(vec![path.clone()])),
        icon_button(icons::MORE_HORIZ, 22.0, "More", Some(Message::OpenMenu(Menu::Songs(vec![path])))),
    ]
    .align_y(Center)
    .width(w);
    if flat {
        return row![picture, names].spacing(20).align_y(Center).into();
    }
    let mut c = column![picture, names].spacing(16).align_x(Center);
    if bars {
        c = c.push(container(Bars::new(app.live.clone(), app.clock.clone(), &app.cfg, 60.0)).width(w));
    }
    c.into()
}

pub(super) fn video(app: &App, w: f32, h: f32, radius: f32) -> El<'_> {
    let note = |body: El<'static>| -> El<'_> {
        let back: El<'_> = match &app.cover {
            Some(c) => image(c.backdrop.clone()).width(w).height(h).content_fit(ContentFit::Cover).border_radius(radius).opacity(0.5f32).into(),
            None => space().into(),
        };
        stack![container(back).width(w).height(h).style(theme::fill(Color::BLACK, radius)), container(body).center(Fill)].width(w).height(h).into()
    };
    match &app.video {
        VideoState::Failed(e) => {
            let more = column![
                icons::icon(icons::ERROR, 34.0).color(Color::WHITE),
                text(e.clone()).size(13.5).color(Color::WHITE).center().width(w * 0.8),
                row![labelled(icons::REFRESH, "Try again", theme::primary, Message::ShowVideo(true)), labelled(icons::MUSIC_NOTE, "Back to the song", dark_button, Message::ShowVideo(false))].spacing(10),
            ];
            note(more.spacing(14).align_x(Center).into())
        }
        VideoState::Ready(_) => {
            let picture = shader(Video { screen: app.screen.clone(), radius }).width(w).height(h);
            // Until the first picture arrives: a black screen with a note under it.
            let under = note(text("Loading the video…").size(13.5).color(Color::WHITE).into());
            mouse_area(stack![under, picture]).on_double_click(Message::Fullscreen).into()
        }
        _ => note(text("Loading the video…").size(13.5).color(Color::WHITE).into()),
    }
}

fn dark_button(_: &iced::Theme, status: button::Status) -> button::Style {
    let lift = if matches!(status, button::Status::Hovered) { 0.3 } else { 0.18 };
    button::Style { background: Some(theme::with_alpha(Color::WHITE, lift).into()), text_color: Color::WHITE, border: iced::Border { radius: 999.0.into(), ..Default::default() }, ..Default::default() }
}

/// The video on the whole screen.
fn full(app: &App) -> El<'_> {
    let aspect = app.video_aspect();
    let w = app.window.width.min(app.window.height * aspect);
    let picture = container(shader(Video { screen: app.screen.clone(), radius: 0.0 }).width(w).height(w / aspect)).center(Fill).style(theme::fill(Color::BLACK, 0.0));
    let over: El<'_> = if app.controls { full_controls(app) } else { none() };
    let watch: Element<'_, Message> = mouse_area(stack![picture, over].width(Fill).height(Fill))
        .on_move(|_| Message::PointerMoved)
        .on_double_click(Message::Fullscreen)
        .interaction(if app.controls { mouse::Interaction::None } else { mouse::Interaction::Hidden })
        .into();
    watch
}

fn full_controls(app: &App) -> El<'_> {
    let Some(song) = &app.current else { return none() };
    let white = |s: String, size, alpha| one_line(s, size).color(theme::with_alpha(Color::WHITE, alpha));
    let shade = |up: bool| {
        let (a, b) = (theme::with_alpha(Color::BLACK, 0.75), theme::with_alpha(Color::BLACK, 0.0));
        theme::gradient(a, b, if up { 180.0 } else { 0.0 })
    };
    let names = column![white(song.title.clone(), 20.0, 1.0).weight(Weight::Bold), white(song.artist.clone(), 14.0, 0.75)];
    let leave = button(icons::icon(icons::FULLSCREEN_EXIT, 22.0).color(Color::WHITE)).padding(9).style(theme::ghost).on_press(Message::Fullscreen);
    let head = container(row![names.width(Fill), quality_button(app, true, dark_button), leave].spacing(10).align_y(Center)).padding(28).width(Fill).style(shade(true));
    let foot = container(column![SeekBar::new(app.clock.clone(), song.track.duration).on_video(), player_bar::controls(app, true)].spacing(10).align_x(Center)).padding([24, 48]).width(Fill).style(shade(false));
    column![head, space().height(Fill), foot].into()
}

//! What the window shows. `root` puts the parts together: the background,
//! the page with its sidebar, side panel and player bar, and on top of those
//! dialogs and menus.

mod dialogs;
pub mod home;
pub mod listening;
mod menus;
pub mod mini;
mod now;
mod panel;
mod player_bar;
mod releases;
mod settings;
pub mod share;
pub mod sidebar;
pub mod songs;

use std::path::Path;
use std::time::Duration;

use iced::font::Weight;
use iced::widget::{button, container, image, mouse_area, opaque, row, sensor, space, stack, text_input, tooltip};
use iced::{mouse, Alignment, Center, Color, ContentFit, Element, Fill};

use crate::app::{App, Drag, Group, Message, Page, SongRef, What, SEARCH_ID};
use crate::ui::widgets::drift::Drift;
use crate::ui::widgets::one_line::{one_line, OneLine};
use crate::ui::widgets::Panes;
use crate::ui::{icons, keys, theme};

type El<'a> = Element<'a, Message>;

pub fn root(app: &App) -> El<'_> {
    // Always the same number of layers: what is typed in a dialog would be
    // lost if a layer under it came or went.
    let toast = match app.status() {
        Some(s) => container(container(text(s).size(13)).padding([10, 18]).max_width(560).style(theme::popup))
            .width(Fill)
            .height(Fill)
            .padding(iced::Padding::ZERO.bottom(if app.mini.is_some() { 12.0 } else { 112.0 - 88.0 * app.glide.now.bar_top }))
            .align_x(Center)
            .align_y(Alignment::End)
            .into(),
        None => none(),
    };
    // What is being dragged, at the pointer.
    let held = match &app.lifted {
        Some(l) => {
            let (glyph, name) = match &l.what {
                What::Playlist(name) => (icons::QUEUE_MUSIC, name.clone()),
                What::Songs(songs, _) => (icons::MUSIC_NOTE, match songs.as_slice() {
                    [one] => app.songs(&songs[..1]).first().map(|s| s.title.clone()).unwrap_or_else(|| one.display().to_string()),
                    all => crate::app::count(all.len(), "song", "songs"),
                }),
            };
            let at = crate::app::pointer();
            let label = row![icons::filled(glyph, 16.0).color(theme::accent()), one_line(name, 13.0).weight(Weight::Medium)].spacing(8).align_y(Center);
            iced::widget::pin(container(label).padding([8, 12]).max_width(260).style(theme::popup)).x(at.x + 14.0).y(at.y + 8.0).into()
        }
        None => none(),
    };
    let dialog = app.dialog.as_ref().map_or_else(none, |d| dialogs::view(app, d));
    let menu = app.menu.as_ref().map_or_else(none, |(m, at)| menus::view(app, m, *at));
    let main = if app.mini.is_some() { mini::view(app) } else { main(app) };
    stack![background(app), main, toast, held, dialog, menu].width(Fill).height(Fill).into()
}

fn none<'a>() -> El<'a> {
    space().into()
}

fn main(app: &App) -> El<'_> {
    let at = app.glide.now;
    let framed = |content| framed(app, content);
    let page = match &app.page {
        Page::Home => home::view(app),
        Page::Artists | Page::Albums | Page::Genres => home::grid(app),
        Page::Listening => listening::view(app),
        Page::Releases(artist) => releases::all(app, artist),
        Page::Release(r) => releases::one(app, r),
        Page::Settings(section) => settings::view(app, *section),
        _ => songs::view(app),
    };
    let beside = app.panel_beside();
    let parts = Panes {
        sidebar: if at.sidebar > 0.0 { framed(sidebar::view(app)) } else { none() },
        sidebar_handle: if app.sidebar() == "full" { handle(Drag::Sidebar) } else { none() },
        page: framed(page),
        panel_handle: if at.panel > 0.0 && beside.is_some() { handle(Drag::Panel) } else { none() },
        // Until it is gone, the panel shows what was in it.
        panel: if at.panel > 0.0 && at.now_playing < 1.0 { framed(panel::view(app, app.last_panel, false)) } else { none() },
        top_bar: top_bar(app),
        player_bar: player_bar::view(app),
        now_playing: if at.now_playing > 0.0 { now::view(app) } else { none() },
    };
    parts.arranged(at, beside, app.glide.is_moving(), now::fills_the_window(app))
}

fn framed<'a>(app: &App, content: El<'a>) -> El<'a> {
    container(content).width(Fill).height(Fill).clip(true).style(theme::panel(app.glass())).into()
}

/// The gap between two panels, for dragging them wider or narrower.
fn handle<'a>(drag: Drag) -> El<'a> {
    mouse_area(space().width(theme::GAP).height(Fill)).interaction(mouse::Interaction::ResizingHorizontally).on_press(Message::DragStart(drag)).into()
}

fn top_bar(app: &App) -> El<'_> {
    let field = text_input("Search songs, artists, albums", &app.query)
        .id(SEARCH_ID)
        .on_input(Message::Search)
        .on_submit(Message::LookOnYoutube)
        .font(icons::font_for(&app.query, Weight::Normal))
        .size(14)
        .padding([9, 16])
        .icon(text_input::Icon { font: icons::OUTLINE, code_point: icons::SEARCH, size: Some(18.into()), spacing: 10.0, side: text_input::Side::Left })
        .style(theme::search);
    let clear: El<'_> = if app.query.is_empty() {
        none()
    } else {
        container(icon_button(icons::CLOSE, 16.0, "Clear", Some(Message::Search(String::new())))).align_x(Alignment::End).center_y(Fill).padding([0, 6]).width(Fill).into()
    };
    let wide = app.window.width > 820.0;
    let add: El<'_> = if wide {
        labelled(icons::ADD, "Add music", theme::secondary, Message::OpenYoutube)
    } else {
        icon_button(icons::ADD, 20.0, &keyed(app, "Add music from YouTube", "add_music"), Some(Message::OpenYoutube))
    };
    let hidden = 1.0 - app.glide.now.sidebar;
    let side: El<'_> = if hidden > 0.0 {
        let show = icon_button(icons::MENU, 20.0, "Show the sidebar", Some(Message::Set(crate::app::Set::Sidebar("full".into()))));
        container(show).width(36.0 * hidden).clip(true).into()
    } else {
        none()
    };
    let is_settings = matches!(app.page, Page::Settings(_));
    row![
        side,
        icon_button(icons::ARROW_BACK, 20.0, &keyed(app, "Back", "page_back"), app.can_go_back().then_some(Message::Back)),
        icon_button(icons::ARROW_FORWARD, 20.0, &keyed(app, "Forward", "page_forward"), app.can_go_forward().then_some(Message::Forward)),
        container(container(stack![field, clear]).max_width(480)).width(Fill),
        add,
        toggle_button(icons::SETTINGS, 20.0, is_settings, &keyed(app, "Settings", "settings"), if is_settings { Message::Back } else { Message::Go(Page::Settings(app.section)) }),
    ]
    .spacing(6)
    .height(40)
    .align_y(Center)
    .into()
}

fn background(app: &App) -> El<'_> {
    let cfg = &app.cfg;
    let plain = |c: Color| -> El<'_> { container(space()).width(Fill).height(Fill).style(theme::fill(c, 0.0)).into() };
    let picture = |handle: image::Handle, veil: Color| -> El<'_> {
        let shown: El<'_> = if cfg.background_kind == "album" && cfg.background_moves && app.now_open {
            Drift::new(handle, app.clock.clone()).into()
        } else {
            image(handle).width(Fill).height(Fill).content_fit(ContentFit::Cover).into()
        };
        stack![shown, container(space()).width(Fill).height(Fill).style(theme::fill(veil, 0.0))].into()
    };
    match cfg.background_kind.as_str() {
        "color" => plain(theme::parse_color_str(&cfg.background_color).unwrap_or_else(theme::base)),
        "gradient" => {
            let from = theme::parse_color_str(&cfg.background_gradient_from).unwrap_or_else(theme::base);
            let to = theme::parse_color_str(&cfg.background_gradient_to).unwrap_or_else(theme::mantle);
            container(space()).width(Fill).height(Fill).style(theme::gradient(from, to, cfg.background_gradient_angle)).into()
        }
        "image" if !cfg.background_image.trim().is_empty() => {
            picture(image::Handle::from_path(crate::config::expand_tilde(cfg.background_image.trim())), theme::with_alpha(theme::base(), cfg.background_dim.max(0.25)))
        }
        "album" => match &app.cover {
            Some(c) => picture(c.backdrop.clone(), theme::with_alpha(theme::base(), c.tone.veil().max(cfg.background_dim))),
            None => plain(theme::base()),
        },
        _ => plain(theme::base()),
    }
}

// ── Parts used everywhere ─────────────────────────────────────────────────────

/// What a button does, and the key for it: "Next (N)".
fn keyed(app: &App, says: &str, action: &str) -> String {
    match keys::key_of(&app.cfg.shortcuts, action) {
        "" => says.into(),
        key => format!("{says} ({})", keys::shown(key)),
    }
}

/// `content` with a line that says what it does after a moment's hover.
fn hint<'a>(content: impl Into<El<'a>>, says: impl Into<String>) -> El<'a> {
    hint_at(content, says, tooltip::Position::Bottom)
}

fn hint_at<'a>(content: impl Into<El<'a>>, says: impl Into<String>, place: tooltip::Position) -> El<'a> {
    tooltip(content, container(text(says.into()).size(12)).padding([5, 9]).max_width(320).style(theme::hint), place)
        .gap(4)
        .delay(Duration::from_millis(500))
        .into()
}

/// A round, quiet button; without a message it is greyed out.
fn icon_button<'a>(glyph: char, size: f32, says: &str, message: Option<Message>) -> El<'a> {
    hint(button(icons::icon(glyph, size)).padding(size * 0.4).style(theme::ghost).on_press_maybe(message), says)
}

/// The same for things that are on or off.
fn toggle_button<'a>(glyph: char, size: f32, on: bool, says: &str, message: Message) -> El<'a> {
    let icon = if on { icons::filled(glyph, size) } else { icons::icon(glyph, size) };
    hint(button(icon).padding(size * 0.4).style(theme::toggle(on)).on_press(message), says)
}

/// A pill with an icon and a word.
fn labelled<'a>(glyph: char, label: &'a str, style: fn(&iced::Theme, button::Status) -> button::Style, message: Message) -> El<'a> {
    button(row![icons::filled(glyph, 18.0), text(label).size(14).font(icons::ui(Weight::Semibold))].spacing(8).align_y(Center))
        .padding([8, 16])
        .style(style)
        .on_press(message)
        .into()
}

/// Text in the interface's font.
fn text<'a>(s: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    let s = s.into_fragment();
    let font = icons::font_for(&s, Weight::Normal);
    iced::widget::text(s).font(font)
}

fn chip<'a>(label: impl Into<String>, on: bool, message: Message) -> El<'a> {
    button(text(label.into()).size(13).font(icons::ui(Weight::Medium))).padding([6, 14]).style(theme::chip(on)).on_press(message).into()
}

/// What YouTube needs and this computer doesn't have, and a button that
/// fetches it.
fn tools(app: &App) -> Option<El<'_>> {
    let missing = &app.tools.missing;
    if !crate::tools::needed(missing) {
        return None;
    }
    let names = crate::tools::listed(missing);
    let size = crate::tools::size(missing);
    let mut c = iced::widget::column![
        icons::filled(icons::SMART_DISPLAY, 40.0).color(theme::accent()),
        heading(if app.tools.getting { "Getting ready…" } else { "One more step for YouTube" }, 17.0),
        container(text(format!("Songs from YouTube need {names}: free programs that aren't on this computer yet. The player can fetch them from their makers, into a folder of its own.")).size(13.5).color(theme::subtext()).align_x(Center)).max_width(440),
    ];
    if let Some(e) = &app.tools.error {
        c = c.push(text(e.as_str()).size(13).color(theme::red()));
    }
    c = c.push(match size {
        Some(size) if app.tools.getting => {
            let done = crate::tools::arrived().min(size);
            iced::widget::column![iced::widget::progress_bar(0.0..=size as f32, done as f32).length(260).girth(6).style(theme::progress), quiet(format!("{done} of about {size} MB"), 12.5)].spacing(8).align_x(Center).into()
        }
        Some(size) => El::from(iced::widget::column![labelled(icons::DOWNLOAD, if app.tools.error.is_some() { "Try again" } else { "Get them" }, theme::primary, Message::GetTools), quiet(format!("About {size} MB"), 12.5)].spacing(8).align_x(Center)),
        None => quiet("Please install them yourself.", 13.0).into(),
    });
    Some(container(c.spacing(12).align_x(Center)).center_x(Fill).padding([24, 16]).into())
}

fn heading(s: impl Into<String>, size: f32) -> OneLine {
    one_line(s, size).weight(Weight::Bold)
}

fn quiet(s: impl Into<String>, size: f32) -> OneLine {
    one_line(s, size).color(theme::subtext())
}

/// A song's cover, looked up once it comes into view.
fn cover<'a>(app: &'a App, path: &Path, size: f32, radius: impl Into<iced::border::Radius>) -> El<'a> {
    let radius = radius.into();
    let large = size > 100.0;
    let picture: El<'a> = match app.thumb(path, large) {
        Some(h) => {
            // (iced 0.14 has the corners of images the wrong way round.)
            let turned = iced::border::Radius { top_left: radius.bottom_right, top_right: radius.bottom_left, bottom_right: radius.top_left, bottom_left: radius.top_right };
            image(h.clone()).width(size).height(size).content_fit(ContentFit::Cover).border_radius(turned).into()
        }
        None => placeholder(icons::MUSIC_NOTE, size, radius),
    };
    if app.thumb_known(path, large) {
        return picture;
    }
    let wanted = path.to_path_buf();
    sensor(picture).key(wanted.clone()).anticipate(200).on_show(move |_| Message::ThumbWanted(wanted.clone(), large)).into()
}

/// The picture of an artist or album, fetched once it comes into view.
fn group_cover<'a>(app: &'a App, g: &Group, size: f32, radius: f32) -> El<'a> {
    let shown = cover(app, &g.cover, size, radius);
    let Some(wanted) = g.picture.clone() else { return shown };
    sensor(shown).key(wanted.clone()).anticipate(200).on_show(move |_| Message::PictureWanted(wanted.clone())).into()
}

/// Four of the covers as one picture.
fn collage<'a>(app: &'a App, songs: &[SongRef], size: f32, radius: f32) -> El<'a> {
    use iced::border;
    let mut four: Vec<&SongRef> = Vec::new();
    // (Songs of one album have the same.)
    for s in songs.iter().filter(|s| !s.album.is_empty()).chain(songs) {
        if four.len() < 4 && !four.iter().any(|o| o.path() == s.path() || !s.album.is_empty() && o.album == s.album) {
            four.push(s);
        }
    }
    let half = size / 2.0;
    match four[..] {
        [a, b, c, d] => iced::widget::column![
            row![cover(app, a.path(), half, border::top_left(radius)), cover(app, b.path(), half, border::top_right(radius))],
            row![cover(app, c.path(), half, border::bottom_left(radius)), cover(app, d.path(), half, border::bottom_right(radius))],
        ]
        .into(),
        [a, ..] => cover(app, a.path(), size, radius),
        [] => placeholder(icons::MUSIC_NOTE, size, radius),
    }
}

fn placeholder<'a>(glyph: char, size: f32, radius: impl Into<iced::border::Radius>) -> El<'a> {
    let radius: iced::border::Radius = radius.into();
    container(icons::filled(glyph, size * 0.42).color(theme::overlay0())).center(size).style(theme::fill(theme::tint(0.07), radius)).into()
}

/// Everything behind a dialog or menu; pressing it closes them.
fn scrim<'a>(close: Message, dark: bool) -> El<'a> {
    let area = container(space()).width(Fill).height(Fill);
    let area = if dark { area.style(theme::scrim) } else { area };
    opaque(mouse_area(area).on_press(close.clone()).on_right_press(close))
}

/// "3 songs · 11 min", "2 h 5 min".
fn length_text(d: Duration) -> String {
    let min = (d.as_secs_f64() / 60.0).round() as u64;
    if min >= 60 { format!("{} h {} min", min / 60, min % 60) } else { format!("{min} min") }
}

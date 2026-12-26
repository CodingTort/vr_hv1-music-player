//! What the window shows. `root` puts the parts together: the background,
//! the page with its sidebar, side panel and player bar, and on top of those
//! dialogs and menus.

mod dialogs;
pub mod home;
mod menus;
mod now;
mod panel;
mod player_bar;
mod settings;
pub mod sidebar;
pub mod songs;

use std::path::Path;
use std::time::Duration;

use iced::font::Weight;
use iced::widget::{button, container, image, mouse_area, opaque, row, sensor, space, stack, text_input, tooltip};
use iced::{mouse, Alignment, Center, Color, ContentFit, Element, Fill};

use crate::app::{App, Drag, Group, Message, Page, SEARCH_ID};
use crate::ui::widgets::one_line::{one_line, OneLine};
use crate::ui::widgets::Panes;
use crate::ui::{icons, theme};

type El<'a> = Element<'a, Message>;

pub fn root(app: &App) -> El<'_> {
    // Always the same number of layers: what is typed in a dialog would be
    // lost if a layer under it came or went.
    let toast = match app.status() {
        Some(s) => container(container(text(s).size(13)).padding([10, 18]).max_width(560).style(theme::popup))
            .width(Fill)
            .height(Fill)
            .padding(iced::Padding::ZERO.bottom(112.0 - 88.0 * app.glide.now.bar_top))
            .align_x(Center)
            .align_y(Alignment::End)
            .into(),
        None => none(),
    };
    let dialog = app.dialog.as_ref().map_or_else(none, |d| dialogs::view(app, d));
    let menu = app.menu.as_ref().map_or_else(none, |(m, at)| menus::view(app, m, *at));
    stack![background(app), main(app), toast, dialog, menu].width(Fill).height(Fill).into()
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
        icon_button(icons::ADD, 20.0, "Add music from YouTube (Y)", Some(Message::OpenYoutube))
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
        icon_button(icons::ARROW_BACK, 20.0, "Back (Alt+←)", app.can_go_back().then_some(Message::Back)),
        icon_button(icons::ARROW_FORWARD, 20.0, "Forward (Alt+→)", app.can_go_forward().then_some(Message::Forward)),
        container(container(stack![field, clear]).max_width(480)).width(Fill),
        add,
        toggle_button(icons::SETTINGS, 20.0, is_settings, "Settings (Ctrl+,)", if is_settings { Message::Back } else { Message::Go(Page::Settings(app.section)) }),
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
        stack![image(handle).width(Fill).height(Fill).content_fit(ContentFit::Cover), container(space()).width(Fill).height(Fill).style(theme::fill(veil, 0.0))].into()
    };
    match cfg.background_kind.as_str() {
        "color" => plain(theme::parse_color_str(&cfg.background_color).unwrap_or_else(theme::base)),
        "gradient" => {
            let from = theme::parse_color_str(&cfg.background_gradient_from).unwrap_or_else(theme::base);
            let to = theme::parse_color_str(&cfg.background_gradient_to).unwrap_or_else(theme::mantle);
            container(space()).width(Fill).height(Fill).style(theme::gradient(from, to, cfg.background_gradient_angle)).into()
        }
        "image" if !cfg.background_image.trim().is_empty() => {
            picture(image::Handle::from_path(crate::config::expand_tilde(cfg.background_image.trim())), theme::with_alpha(theme::base(), 0.25))
        }
        "album" => match &app.cover {
            Some(c) => picture(c.backdrop.clone(), theme::with_alpha(theme::base(), c.tone.veil())),
            None => plain(theme::base()),
        },
        _ => plain(theme::base()),
    }
}

// ── Parts used everywhere ─────────────────────────────────────────────────────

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

fn heading(s: impl Into<String>, size: f32) -> OneLine {
    one_line(s, size).weight(Weight::Bold)
}

fn quiet(s: impl Into<String>, size: f32) -> OneLine {
    one_line(s, size).color(theme::subtext())
}

/// A song's cover, looked up once it comes into view.
fn cover<'a>(app: &'a App, path: &Path, size: f32, radius: f32) -> El<'a> {
    let large = size > 100.0;
    let picture: El<'a> = match app.thumb(path, large) {
        Some(h) => image(h.clone()).width(size).height(size).content_fit(ContentFit::Cover).border_radius(radius).into(),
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

fn placeholder<'a>(glyph: char, size: f32, radius: f32) -> El<'a> {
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

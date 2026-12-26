//! The sidebar: the library's sections and the playlists.

use iced::font::Weight;
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, space};
use iced::{Center, Fill};

use super::{cover, hint_at, icon_button, quiet, text, El};
use crate::app::{App, Menu, Message, Page, APP_NAME};
use crate::persist;
use crate::ui::{icons, theme, widgets::one_line};

const LIBRARY: [(Page, char, &str); 8] = [
    (Page::Home, icons::HOME, "Home"),
    (Page::Songs, icons::LIBRARY_MUSIC, "Songs"),
    (Page::Artists, icons::ARTIST, "Artists"),
    (Page::Albums, icons::ALBUM, "Albums"),
    (Page::Genres, icons::GENRES, "Genres"),
    (Page::Liked, icons::FAVORITE, "Liked songs"),
    (Page::Recent, icons::HISTORY, "Recently played"),
    (Page::MostPlayed, icons::TRENDING_UP, "Most played"),
];

/// Whether `entry` is where the listener is: an artist's page counts as Artists.
fn is_here(app: &App, entry: &Page) -> bool {
    match &app.page {
        Page::Artist(_) => *entry == Page::Artists,
        Page::Album(_) => *entry == Page::Albums,
        Page::Genre(_) => *entry == Page::Genres,
        p => p == entry,
    }
}

pub fn view(app: &App) -> El<'_> {
    let entry = |page: Page, glyph: char, label: String| -> El<'_> {
        let here = is_here(app, &page);
        let icon = if here { icons::filled(glyph, 20.0).color(theme::accent()) } else { icons::icon(glyph, 20.0) };
        button(row![icon, one_line(label, 14.0).weight(if here { Weight::Semibold } else { Weight::Medium }).width(Fill)].spacing(14).align_y(Center))
            .width(Fill)
            .padding([8, 12])
            .style(theme::nav(here))
            .on_press(Message::Go(page))
            .into()
    };
    let title = |s: &'static str| container(text(s).size(12).font(icons::ui(Weight::Semibold)).color(theme::overlay0())).padding(iced::Padding::from([0, 12]).top(16).bottom(4));

    let mut list = column![].spacing(2).padding([0, 8]);
    for (i, (page, glyph, label)) in LIBRARY.into_iter().enumerate() {
        if i == 5 {
            list = list.push(title("Yours"));
        }
        list = list.push(entry(page, glyph, label.into()));
    }
    list = list.push(
        row![
            title("Playlists").width(Fill),
            icon_button(icons::ADD, 16.0, "New playlist (C)", Some(Message::AskNew(Vec::new()))),
            icon_button(icons::MORE_HORIZ, 16.0, "Import a playlist", Some(Message::OpenMenu(Menu::Playlists))),
        ]
        .align_y(iced::Alignment::End),
    );
    let names = persist::playlist_names();
    if names.is_empty() {
        list = list.push(container(quiet("None yet", 13.0)).padding([4, 12]));
    }
    for name in names {
        let page = Page::Playlist(name.clone());
        list = list.push(mouse_area(entry(page, icons::QUEUE_MUSIC, name.clone())).on_right_press(Message::OpenMenu(Menu::Playlist(name))));
    }

    column![
        row![image(app.logo.clone()).width(26).height(26), one_line(APP_NAME, 14.0).weight(Weight::Bold).width(Fill)]
            .spacing(10)
            .align_y(Center)
            .padding(iced::Padding::from([0, 18]).top(16).bottom(12)),
        scrollable(list.push(space().height(8))).height(Fill).style(theme::scrollbar).direction(super::songs::thin()),
    ]
    .into()
}

/// Only the icons, for narrow windows or by choice.
pub fn narrow(app: &App) -> El<'_> {
    let entry = |page: Page, glyph: char, label: String| -> El<'_> {
        let here = is_here(app, &page);
        let first = match &page {
            Page::Playlist(name) => persist::get(|db| db.playlists.get(name)?.iter().find(|p| app.song(p).is_some()).cloned()),
            _ => None,
        };
        // Playlists are told apart by their covers.
        let (icon, padding): (El<'_>, _) = match first {
            Some(song) => (cover(app, &song, 30.0, 6.0), 8),
            None if here => (icons::filled(glyph, 22.0).color(theme::accent()).into(), 12),
            None => (icons::icon(glyph, 22.0).into(), 12),
        };
        hint_at(button(container(icon).center_x(Fill)).width(48).padding([padding, 0]).style(theme::nav(here)).on_press(Message::Go(page)), label, Position::Right)
    };
    let mut list = column![].spacing(2).width(Fill).align_x(Center);
    for (page, glyph, label) in LIBRARY {
        list = list.push(entry(page, glyph, label.into()));
    }
    for name in persist::playlist_names() {
        list = list.push(mouse_area(entry(Page::Playlist(name.clone()), icons::QUEUE_MUSIC, name.clone())).on_right_press(Message::OpenMenu(Menu::Playlist(name))));
    }
    column![
        container(image(app.logo.clone()).width(28).height(28)).center_x(Fill).padding(iced::Padding::ZERO.top(14).bottom(10)),
        scrollable(list).height(Fill).style(theme::scrollbar).direction(super::songs::thin()),
        container(icon_button(icons::ADD, 20.0, "New playlist (C)", Some(Message::AskNew(Vec::new())))).center_x(Fill).padding([8, 0]),
    ]
    .into()
}

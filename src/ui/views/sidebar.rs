//! The sidebar: the library's sections and the playlists, or only their icons.

use iced::font::Weight;
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, space};
use iced::{Center, Fill};

use super::{cover, hint_at, icon_button, quiet, El};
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

/// As wide as its icons need. They stay where they are in the wide one.
pub const ICONS_WIDTH: f32 = 60.0;

pub fn view(app: &App) -> El<'_> {
    let narrow = app.glide.now.sidebar_width < 110.0;
    let entry = |page: Page, glyph: char, label: String| -> El<'_> {
        let here = is_here(app, &page);
        let first = match &page {
            Page::Playlist(name) if narrow => persist::get(|db| db.playlists.get(name)?.iter().find(|p| app.song(p).is_some()).cloned()),
            _ => None,
        };
        let icon: El<'_> = match first {
            // Without their names, playlists are told apart by their covers.
            Some(song) => return hint_at(button(cover(app, &song, 30.0, 6.0)).padding([3, 7]).style(theme::nav(here)).on_press(Message::Go(page)), label, Position::Right),
            None if here => icons::filled(glyph, 20.0).color(theme::accent()).into(),
            None => icons::icon(glyph, 20.0).into(),
        };
        let name = one_line(label.clone(), 14.0).weight(if here { Weight::Semibold } else { Weight::Medium }).width(Fill);
        let button = button(row![icon, name].spacing(14).align_y(Center)).width(Fill).padding([8, 12]).style(theme::nav(here)).on_press(Message::Go(page));
        if narrow { hint_at(button, label, Position::Right) } else { button.into() }
    };
    let title = |s: &'static str| container(one_line(s, 12.0).weight(Weight::Semibold).color(theme::overlay0())).padding(iced::Padding::from([0, 12]).top(16).bottom(4)).height(TITLE);

    let mut list = column![].spacing(2).padding([0, 8]);
    for (i, (page, glyph, label)) in LIBRARY.into_iter().enumerate() {
        if i == 5 {
            list = list.push(if narrow {
                container(container(space()).width(20).height(1).style(theme::fill(theme::tint(0.16), 0.0))).padding([0, 12]).height(TITLE).align_y(Center)
            } else {
                title("Yours")
            });
        }
        list = list.push(entry(page, glyph, label.into()));
    }
    let new = icon_button(icons::ADD, 16.0, "New playlist (C)", Some(Message::AskNew(Vec::new())));
    list = list.push(if narrow {
        row![space().width(8), new].height(TITLE).align_y(iced::Alignment::End)
    } else {
        let more = icon_button(icons::MORE_HORIZ, 16.0, "Import a playlist", Some(Message::OpenMenu(Menu::Playlists)));
        row![title("Playlists").width(Fill), new, more].height(TITLE).align_y(iced::Alignment::End)
    });
    let names = persist::playlist_names();
    if names.is_empty() && !narrow {
        list = list.push(container(quiet("None yet", 13.0)).padding([4, 12]));
    }
    for name in names {
        let page = Page::Playlist(name.clone());
        list = list.push(mouse_area(entry(page, icons::QUEUE_MUSIC, name.clone())).on_right_press(Message::OpenMenu(Menu::Playlist(name))));
    }

    column![
        row![image(app.logo.clone()).width(26).height(26), one_line(APP_NAME, 14.0).weight(Weight::Bold).width(Fill)]
            .spacing(8)
            .align_y(Center)
            .padding(iced::Padding::ZERO.left(17).right(9).top(16).bottom(12)),
        scrollable(list.push(space().height(8))).height(Fill).style(theme::scrollbar).direction(super::songs::thin()),
    ]
    .into()
}

/// Height of the words between the entries.
const TITLE: f32 = 36.0;

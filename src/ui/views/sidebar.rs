//! The sidebar: the library's sections and the playlists, or only their icons.

use iced::font::Weight;
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, space};
use iced::{Center, Fill};

use super::{cover, hint_at, icon_button, keyed, quiet, El};
use crate::app::{App, Menu, Message, Page, Spot, What, APP_NAME};
use crate::persist;
use crate::ui::widgets::{one_line, Grip};
use crate::ui::{icons, theme};

/// The page, icon and name of an entry in the settings.
pub fn entry_of(id: &str) -> Option<(Page, char, &'static str)> {
    Some(match id {
        "home" => (Page::Home, icons::HOME, "Home"),
        "songs" => (Page::Songs, icons::LIBRARY_MUSIC, "Songs"),
        "artists" => (Page::Artists, icons::ARTIST, "Artists"),
        "albums" => (Page::Albums, icons::ALBUM, "Albums"),
        "genres" => (Page::Genres, icons::GENRES, "Genres"),
        "liked" => (Page::Liked, icons::FAVORITE, "Liked songs"),
        "recent" => (Page::Recent, icons::HISTORY, "Recently played"),
        "most_played" => (Page::MostPlayed, icons::TRENDING_UP, "Most played"),
        "listening" => (Page::Listening, icons::INSIGHTS, "Your listening"),
        _ => return None,
    })
}

/// Pages about the listener rather than the library.
fn is_yours(page: &Page) -> bool {
    matches!(page, Page::Liked | Page::Recent | Page::MostPlayed | Page::Listening)
}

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
        let own = page.pictured().and_then(|p| crate::pictures::own(&p));
        let chosen = own.is_some();
        let first = match &page {
            Page::Playlist(name) if narrow => own.or_else(|| persist::get(|db| db.playlists.get(name)?.iter().find(|p| app.song(p).is_some()).cloned())),
            _ => own,
        };
        let icon: El<'_> = match first {
            Some(picture) if !narrow => cover(app, &picture, 24.0, 5.0),
            // Without their names, playlists are told apart by their covers.
            Some(song) => return hint_at(button(cover(app, &song, 30.0, 6.0)).padding([3, 7]).style(theme::nav(here)).on_press(Message::Go(page)), label, Position::Right),
            None if here => icons::filled(glyph, 20.0).color(theme::accent()).into(),
            None => icons::icon(glyph, 20.0).into(),
        };
        let name = one_line(label.clone(), 14.0).weight(if here { Weight::Semibold } else { Weight::Medium }).width(Fill);
        let (gap, pad) = if chosen { (12, [6, 10]) } else { (14, [8, 12]) };
        let button = button(row![icon, name].spacing(gap).align_y(Center)).width(Fill).padding(pad).style(theme::nav(here)).on_press(Message::Go(page));
        if narrow { hint_at(button, label, Position::Right) } else { button.into() }
    };
    let title = |s: &'static str| container(one_line(s, 12.0).weight(Weight::Semibold).color(theme::overlay0())).padding(iced::Padding::from([0, 12]).top(16).bottom(4)).height(TITLE);

    // (The gaps belong to the entries: something may be dropped there.)
    let mut list = column![].padding([0, 8]);
    let entries: Vec<_> = app.cfg.sidebar_items.iter().filter_map(|id| entry_of(id)).collect();
    // A title over the listener's own pages, if they stand together.
    let yours = entries.iter().position(|e| is_yours(&e.0)).filter(|&i| i > 0 && entries[i..].iter().all(|e| is_yours(&e.0)));
    for (i, (page, glyph, label)) in entries.into_iter().enumerate() {
        if yours == Some(i) {
            list = list.push(if narrow {
                container(container(space()).width(20).height(1).style(theme::fill(theme::tint(0.16), 0.0))).padding([0, 12]).height(TITLE).align_y(Center)
            } else {
                title("Yours")
            });
        }
        let (spot, mark) = if page == Page::Liked { app.spot(Spot::Liked) } else { (None, None) };
        list = list.push(Grip::new(container(entry(page, glyph, label.into())).padding([1, 0]), None).spot(spot, mark));
    }
    let new = icon_button(icons::ADD, 16.0, &keyed(app, "New playlist", "new_playlist"), Some(Message::AskNew(Vec::new())));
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
        let (spot, mark) = app.spot(Spot::Playlist(name.clone()));
        let entry = mouse_area(entry(page, icons::QUEUE_MUSIC, name.clone())).on_right_press(Message::OpenMenu(Menu::Playlist(name.clone())));
        list = list.push(Grip::new(container(entry).padding([1, 0]), Some(Message::Lift(What::Playlist(name)))).spot(spot, mark));
    }

    // A newer version of the player.
    let newer: El<'_> = match app.newer.as_ref().filter(|_| !narrow) {
        Some(n) => {
            let close = icon_button(icons::CLOSE, 15.0, "Not now", Some(Message::HideNewer(false)));
            let head = row![one_line(format!("Version {} is out", n.version), 13.5).weight(Weight::Semibold).width(Fill), close].align_y(Center);
            let look = button(one_line("See what's new", 12.5).weight(Weight::Medium)).padding([6, 12]).style(theme::primary).on_press(Message::HideNewer(true));
            container(container(column![head, look].spacing(4)).padding(iced::Padding::from([8, 8]).left(14).bottom(12)).width(Fill).style(theme::fill(theme::tint(0.07), theme::small_radius()))).padding(8).into()
        }
        None => space().into(),
    };
    column![
        row![image(app.logo.clone()).width(26).height(26), one_line(APP_NAME, 14.0).weight(Weight::Bold).width(Fill)]
            .spacing(8)
            .align_y(Center)
            .padding(iced::Padding::ZERO.left(17).right(9).top(16).bottom(12)),
        scrollable(list.push(space().height(8))).height(Fill).style(theme::scrollbar).direction(super::songs::thin()),
        newer,
    ]
    .into()
}

/// Height of the words between the entries.
const TITLE: f32 = 38.0;

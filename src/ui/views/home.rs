//! The Home page and the card grids of artists, albums and genres.

use std::path::Path;

use iced::font::Weight;
use iced::widget::{button, column, container, hover, mouse_area, row, scrollable, space};
use iced::{Alignment, Center, Fill};

use super::songs::{list_height, thin};
use super::{chip, cover, heading, labelled, one_line, quiet, text, El};
use crate::app::{count, App, Group, Menu, Message, Page, SongRef, LIST_ID};
use crate::ui::{icons, theme};

const GAP: f32 = 18.0;
const SIDE: f32 = 24.0;

/// How many cards go on a row, and how wide each is.
fn cards(app: &App) -> (usize, f32) {
    let width = app.page_width() - 2.0 * SIDE;
    let want = if app.cfg.density == "compact" { 124.0 } else { 150.0 };
    let n = (((width + GAP) / (want + GAP)).floor() as usize).max(2);
    (n, (width - GAP * (n - 1) as f32) / n as f32)
}

/// A cover with a name under it, and a play button while pointed at.
fn card<'a>(app: &'a App, art: &Path, title: String, below: String, size: f32, open: Message, play: Message, menu: Menu, round: bool) -> El<'a> {
    let radius = if round { size / 2.0 } else { theme::small_radius() };
    let play = container(button(icons::filled(icons::PLAY_ARROW, 26.0)).padding(10).style(theme::primary).on_press(play)).width(size).height(size).padding(10).align_x(Alignment::End).align_y(Alignment::End);
    let words = column![one_line(title, 14.0).weight(Weight::Semibold), quiet(below, 12.5)].width(size).align_x(if round { Center } else { Alignment::Start });
    let body = column![hover(cover(app, art, size, radius), play), words].spacing(8);
    mouse_area(button(body).padding(0).style(|_, _| button::Style { text_color: theme::text(), ..Default::default() }).on_press(open)).on_right_press(Message::OpenMenu(menu)).into()
}

fn song_card<'a>(app: &'a App, song: &SongRef, size: f32, from: &Page) -> El<'a> {
    let path = song.path().to_path_buf();
    let play = Message::PlayFrom(from.clone(), Some(path.clone()));
    card(app, song.path(), song.title.clone(), song.artist.clone(), size, play.clone(), play, Menu::Songs(vec![path]), false)
}

fn group_card<'a>(app: &'a App, g: &Group, size: f32, page: fn(String) -> Page) -> El<'a> {
    let here = page(g.name.clone());
    let is_album = matches!(here, Page::Album(_));
    let below = if is_album { g.artist.clone() } else { count(g.count, "song", "songs") };
    let round = matches!(here, Page::Artist(_));
    card(app, &g.cover, g.name.clone(), below, size, Message::Go(here.clone()), Message::PlayFrom(here.clone(), None), Menu::Group(here), round)
}

pub fn section_name(id: &str) -> &'static str {
    match id {
        "recent" => "Listen again",
        "most_played" => "Most played",
        "liked" => "Liked songs",
        "artists" => "Artists",
        _ => "Albums",
    }
}

pub fn view(app: &App) -> El<'_> {
    use chrono::Timelike;
    let hello = match chrono::Local::now().hour() {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    };
    if app.scanned && app.library.is_empty() {
        let welcome = column![
            icons::filled(icons::LIBRARY_MUSIC, 56.0).color(theme::accent()),
            heading("Welcome", 28.0),
            text("Add songs from YouTube, or choose the folder your music is in.").size(14).color(theme::subtext()),
            space().height(8),
            row![
                labelled(icons::ADD, "Add music", theme::primary, Message::OpenYoutube),
                labelled(icons::FOLDER_OPEN, "Choose folder", theme::secondary, Message::PickFolder),
            ]
            .spacing(12),
        ];
        return container(welcome.spacing(8).align_x(Center)).center(Fill).into();
    }

    let (n, size) = cards(app);
    let mut page = column![].spacing(30).padding(SIDE).width(Fill);
    let mut top = row![heading(hello, 28.0).width(Fill)].spacing(10).align_y(Center);
    if !app.library.is_empty() {
        top = top.push(labelled(icons::SHUFFLE, "Shuffle all", theme::primary, Message::ShufflePage(Page::Songs)));
    }
    page = page.push(top);

    for id in &app.cfg.home_sections {
        let see_all = |p: Page| Message::Go(p);
        let (cards, all): (Vec<El<'_>>, Page) = match id.as_str() {
            "recent" | "most_played" | "liked" => {
                let from = match id.as_str() {
                    "recent" => Page::Recent,
                    "most_played" => Page::MostPlayed,
                    _ => Page::Liked,
                };
                (app.songs_of(&from).iter().take(n).map(|s| song_card(app, s, size, &from)).collect(), from)
            }
            "artists" => (app.artists.iter().take(n).map(|g| group_card(app, g, size, Page::Artist)).collect(), Page::Artists),
            _ => (app.albums.iter().take(n).map(|g| group_card(app, g, size, Page::Album)).collect(), Page::Albums),
        };
        if cards.is_empty() {
            continue;
        }
        let head = row![heading(section_name(id), 19.0).width(Fill), chip("See all", false, see_all(all))].align_y(Center);
        page = page.push(column![head, row(cards).spacing(GAP)].spacing(14));
    }
    scrollable(page).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar).into()
}

/// All artists, albums or genres. Like the song lists, only what is in view
/// is built.
pub fn grid(app: &App) -> El<'_> {
    let (title, groups, page): (_, _, fn(String) -> Page) = match app.page {
        Page::Artists => ("Artists", &app.artists, Page::Artist),
        Page::Albums => ("Albums", &app.albums, Page::Album),
        _ => ("Genres", &app.genres, Page::Genre),
    };
    const HEAD: f32 = 84.0;
    let (n, size) = cards(app);
    let row_h = size + 54.0 + GAP;
    let is_artists = app.page == Page::Artists;
    let hidden = app.hidden.iter().filter(|(_, artist)| *artist == is_artists).count();
    let mut head = row![heading(title, 28.0).width(Fill), quiet(groups.len().to_string(), 14.0)].spacing(12).align_y(Center).height(HEAD);
    if hidden > 0 && app.page != Page::Genres {
        head = head.push(chip(format!("Show {hidden} hidden"), false, Message::Unhide));
    }
    if groups.is_empty() {
        let (say, more) = match app.page {
            _ if !app.scanned => ("Loading your music…", ""),
            Page::Artists => ("No artists yet", "They show up as you add music."),
            Page::Albums => ("No albums yet", "Songs from YouTube have none. You can add one: right-click a song, then “Edit details”."),
            _ => ("No genres yet", "You can add one: right-click a song, then “Edit details”."),
        };
        let empty = column![icons::icon(icons::ALBUM, 44.0).color(theme::overlay0()), heading(say, 17.0), text(more).size(13.5).color(theme::subtext()).center()].spacing(8).align_x(Center);
        return column![head, container(empty).center_x(Fill).padding([60, 24])].padding([0.0, SIDE]).into();
    }
    let rows = groups.len().div_ceil(n);
    let first = (((app.scroll - HEAD) / row_h).floor().max(0.0) as usize).min(rows);
    let last = (((app.scroll + list_height(app) - HEAD) / row_h).ceil().max(1.0) as usize + 1).min(rows);
    let mut page_rows = column![head, space().height(first as f32 * row_h)];
    for r in first..last {
        let part = &groups[r * n..((r + 1) * n).min(groups.len())];
        page_rows = page_rows.push(row(part.iter().map(|g| group_card(app, g, size, page))).spacing(GAP).height(row_h));
    }
    page_rows = page_rows.push(space().height((rows - last) as f32 * row_h));
    let list = scrollable(page_rows.padding([0.0, SIDE]).width(Fill)).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar);
    list.on_scroll(|v| Message::Scrolled(v.absolute_offset().y)).into()
}

//! Pages that are a list of songs: the whole library, an artist, an album, a
//! playlist, search results… Only the rows in view are built, so a library
//! of thousands scrolls like one of twenty.

use std::time::Duration;

use iced::font::Weight;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{button, column, container, hover, keyed_column, mouse_area, row, scrollable, space, stack};
use iced::{mouse, Alignment, Center, Element, Fill, Length};

use super::{chip, cover, group_cover, heading, icon_button, labelled, length_text, one_line, placeholder, quiet, El};
use crate::app::{count, App, Field, Menu, Message, Page, SongRef, LIST_ID};
use crate::library::models::same_name;
use crate::persist::{self, TableColumn};
use crate::ui::{icons, theme};

const HEADINGS: f32 = 38.0;
const ALBUM: f32 = 60.0;

/// A scrollbar that stays out of the way.
pub fn thin() -> Direction {
    Direction::Vertical(Scrollbar::new().width(6).scroller_width(6).margin(3))
}

fn compact(app: &App) -> bool {
    app.cfg.density == "compact"
}

fn row_height(app: &App) -> f32 {
    if compact(app) { 42.0 } else { 58.0 }
}

fn header_height(app: &App) -> f32 {
    match app.page {
        Page::Search => 112.0,
        _ if app.page_width() < 560.0 => 150.0,
        _ => 208.0,
    }
}

/// How much of the list the window shows at once.
pub fn list_height(app: &App) -> f32 {
    let bar = if app.cfg.progress_style == "edge" { 72.0 } else { 88.0 };
    (app.window.height - bar - 40.0 - 4.0 * theme::GAP).max(100.0)
}

/// Goes through the list with the position and height of each row: an album's
/// name (when grouped) or a song.
fn each_row<'a>(app: &'a App, mut f: impl FnMut(f32, f32, Result<usize, &'a str>)) {
    let mut y = header_height(app) + HEADINGS;
    let h = row_height(app);
    let mut album: Option<&str> = None;
    for (i, song) in app.list.iter().enumerate() {
        if app.grouped && !album.is_some_and(|a| same_name(a, &song.album)) {
            album = Some(&song.album);
            f(y, ALBUM, Err(&song.album));
            y += ALBUM;
        }
        f(y, h, Ok(i));
        y += h;
    }
}

/// Top and bottom of a song's row, leaving room for the column names that
/// stay at the top.
pub fn row_span(app: &App, i: usize) -> (f32, f32) {
    let mut span = (0.0, 0.0);
    each_row(app, |y, h, what| {
        if what == Ok(i) {
            span = (y - HEADINGS, y + h);
        }
    });
    span
}

pub fn view(app: &App) -> El<'_> {
    if app.list.is_empty() {
        return column![header(app), container(empty(app)).center_x(Fill).padding([48, 24])].into();
    }
    let columns = shown_columns(app);
    let (from, to) = (app.scroll - 240.0, app.scroll + list_height(app) + 240.0);
    let (mut before, mut after) = (0.0, 0.0);
    let mut rows: Vec<(usize, El<'_>)> = Vec::new();
    each_row(app, |y, h, what| {
        if y + h < from {
            before += h;
        } else if y > to {
            after += h;
        } else {
            rows.push(match what {
                Ok(i) => (i, song_row(app, i, &columns)),
                Err(album) => (usize::MAX - rows.len(), album_heading(album)),
            });
        }
    });
    let list = column![header(app), headings(app, &columns), space().height(before), keyed_column(rows), space().height(after + 16.0)];
    let list = scrollable(list).id(LIST_ID).height(Fill).width(Fill).direction(thin()).style(theme::scrollbar).on_scroll(|v| Message::Scrolled(v.absolute_offset().y));
    // The column names stay in view.
    let stuck: El<'_> = if app.scroll > header_height(app) {
        let back = theme::with_alpha(theme::mantle(), 0.97);
        container(headings(app, &columns)).style(move |_| container::Style { background: Some(back.into()), border: iced::Border { radius: iced::border::top(theme::corner_radius()), ..Default::default() }, ..Default::default() }).into()
    } else {
        space().into()
    };
    stack![list, stuck].into()
}

/// The page's picture, name, and what can be done with all of it.
fn header(app: &App) -> El<'_> {
    if app.page == Page::Search {
        let fields = [("All", Field::All), ("Title", Field::Title), ("Artist", Field::Artist), ("Album", Field::Album), ("Genre", Field::Genre)];
        let chips = row(fields.map(|(label, f)| chip(label, app.field == f, Message::SearchIn(f)))).spacing(8);
        return container(column![heading(format!("Results for “{}”", app.query.trim()), 22.0), chips].spacing(14)).padding(iced::Padding::from([0, 24]).top(22)).height(header_height(app)).into();
    }
    let songs = &app.list;
    let small = app.page_width() < 560.0;
    let size = if small { 102.0 } else { 160.0 };
    let (kind, name, glyph) = match &app.page {
        Page::Artist(n) => ("Artist", n.clone(), icons::ARTIST),
        Page::Album(n) => ("Album", n.clone(), icons::ALBUM),
        Page::Genre(n) => ("Genre", n.clone(), icons::GENRES),
        Page::Playlist(n) => ("Playlist", n.clone(), icons::QUEUE_MUSIC),
        Page::Liked => ("Yours", "Liked songs".into(), icons::FAVORITE),
        Page::Recent => ("Yours", "Recently played".into(), icons::HISTORY),
        Page::MostPlayed => ("Yours", "Most played".into(), icons::TRENDING_UP),
        _ => ("Library", "Songs".into(), icons::LIBRARY_MUSIC),
    };
    let radius = theme::small_radius();
    let picture: El<'_> = match (&app.page, app.group_of(&app.page), songs.first()) {
        (Page::Artist(_), Some(g), _) => group_cover(app, g, size, size / 2.0),
        (_, Some(g), _) => group_cover(app, g, size, radius),
        (Page::Artist(_) | Page::Album(_) | Page::Genre(_) | Page::Playlist(_), None, Some(s)) => cover(app, s.path(), size, radius),
        (Page::Liked | Page::Recent | Page::MostPlayed | Page::Songs, ..) => container(icons::filled(glyph, size * 0.42).color(theme::on(theme::accent())))
            .center(size)
            .style(move |t: &iced::Theme| {
                let mut s = theme::gradient(theme::accent(), theme::lerp_color(theme::accent(), theme::base(), 0.55), 135.0)(t);
                s.border.radius = radius.into();
                s
            })
            .into(),
        _ => placeholder(glyph, size, radius),
    };
    let total: Duration = songs.iter().map(|s| s.track.duration).sum();
    let mut about = format!("{} · {}", count(songs.len(), "song", "songs"), length_text(total));
    if let (Page::Album(_), Some(s)) = (&app.page, songs.first()) {
        let same = songs.iter().all(|o| same_name(&o.artist, &s.artist));
        about = format!("{} · {about}", if same { &s.artist } else { "Various artists" });
    }
    let more: El<'_> = match &app.page {
        Page::Playlist(n) => icon_button(icons::MORE_HORIZ, 20.0, "More", Some(Message::OpenMenu(Menu::Playlist(n.clone())))),
        p @ (Page::Artist(_) | Page::Album(_) | Page::Genre(_)) => icon_button(icons::MORE_HORIZ, 20.0, "More", Some(Message::OpenMenu(Menu::Group(p.clone())))),
        _ => space().into(),
    };
    let buttons: El<'_> = if songs.is_empty() {
        more
    } else {
        row![
            labelled(icons::PLAY_ARROW, "Play", theme::primary, Message::PlayFrom(app.page.clone(), None)),
            labelled(icons::SHUFFLE, "Shuffle", theme::secondary, Message::ShufflePage(app.page.clone())),
            more,
        ]
        .spacing(10)
        .align_y(Center)
        .into()
    };
    let kind: El<'_> = if small { space().into() } else { quiet(kind, 12.5).into() };
    let text = column![kind, heading(name, if small { 22.0 } else { 34.0 }).width(Fill), quiet(about, 13.5), space().height(8), buttons].spacing(2).width(Fill);
    let glow = theme::with_alpha(theme::accent(), if theme::is_light() { 0.16 } else { 0.14 });
    container(row![picture, text].spacing(24).align_y(Center))
        .padding(24)
        .width(Fill)
        .height(header_height(app))
        .style(move |t: &iced::Theme| {
            // Follows the round corners of the panel it starts at.
            let mut s = theme::gradient(glow, theme::with_alpha(glow, 0.0), 180.0)(t);
            s.border.radius = iced::border::top(theme::corner_radius());
            s
        })
        .into()
}

fn empty(app: &App) -> El<'_> {
    let (glyph, say, more) = match &app.page {
        _ if !app.scanned => (icons::LIBRARY_MUSIC, "Loading your music…", ""),
        Page::Search if app.query.trim().is_empty() => (icons::SEARCH, "Type to search your music", ""),
        Page::Search => (icons::SEARCH, "No songs match that", "Try other words, or look for it on YouTube."),
        Page::Liked => (icons::FAVORITE, "No liked songs yet", "Press the heart next to a song you love."),
        Page::Recent | Page::MostPlayed => (icons::HISTORY, "Nothing played yet", "Songs you play show up here."),
        Page::Playlist(_) => (icons::PLAYLIST_ADD, "This playlist is empty", "Right-click a song and choose “Add to playlist”."),
        _ => (icons::LIBRARY_MUSIC, "No music here yet", "Add songs from YouTube, or choose your music folder in the settings."),
    };
    let mut c = column![icons::icon(glyph, 44.0).color(theme::overlay0()), heading(say, 17.0), quiet(more, 13.5)].spacing(8).align_x(Center);
    if app.scanned && matches!(app.page, Page::Search | Page::Songs) {
        c = c.push(space().height(8)).push(labelled(icons::ADD, "Add music", theme::primary, Message::OpenYoutube));
    }
    c.into()
}

// ── The table ─────────────────────────────────────────────────────────────────

fn width_of(col: TableColumn) -> Length {
    use TableColumn::*;
    match col {
        TrackNumber => 36.into(),
        Title => Length::FillPortion(5),
        Artist | Album => Length::FillPortion(3),
        Genre => Length::FillPortion(2),
        Year => 56.into(),
        DiscNumber => 48.into(),
        Duration => 72.into(),
        Plays => 60.into(),
        DatePlayed => 132.into(),
    }
}

/// The columns chosen by the listener that fit. When space gets tight the
/// least useful ones go first; the title always stays.
fn shown_columns(app: &App) -> Vec<TableColumn> {
    use TableColumn::*;
    let need = |c: &TableColumn| match c {
        TrackNumber => 48.0,
        Title => 240.0,
        Artist | Album => 130.0,
        Genre => 100.0,
        Year | DiscNumber | Plays => 64.0,
        Duration => 76.0,
        DatePlayed => 140.0,
    };
    let mut cols = persist::get(|db| db.table_columns.clone());
    if !cols.contains(&Title) {
        cols.insert(0, Title);
    }
    let room = app.page_width() - 110.0;
    for least in [DatePlayed, DiscNumber, Genre, Year, Album, Plays, Artist, TrackNumber] {
        if cols.iter().map(need).sum::<f32>() <= room {
            break;
        }
        cols.retain(|c| *c != least);
    }
    cols
}

fn headings<'a>(app: &'a App, columns: &[TableColumn]) -> El<'a> {
    let cells = columns.iter().map(|&c| {
        let sorted = app.sort.filter(|(s, _)| *s == c);
        let color = if sorted.is_some() { theme::text() } else { theme::subtext() };
        let mut label = row![one_line(c.label(), 12.5).weight(Weight::Medium).color(color)].spacing(4).align_y(Center);
        if let Some((_, up)) = sorted {
            label = label.push(icons::icon(if up { icons::ARROW_UPWARD } else { icons::ARROW_DOWNWARD }, 13.0).color(theme::accent()));
        }
        let cell = button(label).padding(0).style(|t, s| iced::widget::button::Style { background: None, ..theme::ghost(t, s) }).on_press(Message::SortBy(c));
        container(cell).width(width_of(c)).into()
    });
    let bar = row(cells).push(container(icon_button(icons::TUNE, 15.0, "Columns", Some(Message::OpenMenu(Menu::Columns)))).width(64).align_x(Alignment::End)).spacing(12).align_y(Center);
    mouse_area(container(bar).padding([0, 20]).height(HEADINGS).align_y(Center)).on_right_press(Message::OpenMenu(Menu::Columns)).into()
}

fn album_heading<'a>(album: &str) -> El<'a> {
    let (name, page) = if album.is_empty() { ("No album", None) } else { (album, Some(Page::Album(album.to_string()))) };
    let label = row![icons::filled(icons::ALBUM, 18.0).color(theme::accent()), heading(name, 15.0)].spacing(10).align_y(Center);
    container(button(label).padding([4, 8]).style(theme::ghost).on_press_maybe(page.map(Message::Go))).padding([0, 12]).height(ALBUM).align_y(Center).into()
}

/// Text that goes somewhere when clicked.
fn link<'a>(label: String, size: f32, to: Page) -> El<'a> {
    let there = mouse_area(quiet(label, size)).interaction(mouse::Interaction::Pointer).on_press(Message::Go(to));
    container(there).width(Fill).into()
}

fn song_row<'a>(app: &'a App, i: usize, columns: &[TableColumn]) -> El<'a> {
    let song: &SongRef = &app.list[i];
    let (t, path) = (&song.track, song.path().to_path_buf());
    let here = app.is_current(&path);
    let small = compact(app);
    let thumb = if small { 30.0 } else { 44.0 };
    let radius = theme::small_radius().min(8.0);
    let artist_below = !columns.contains(&TableColumn::Artist) && !small;

    let cells = columns.iter().map(|&c| -> El<'a> {
        let number = |n: Option<u32>| quiet(n.map(|n| n.to_string()).unwrap_or_default(), 13.0).into();
        let cell: El<'a> = match c {
            TableColumn::TrackNumber if here => icons::filled(icons::GRAPHIC_EQ, 18.0).color(theme::accent()).into(),
            TableColumn::TrackNumber if matches!(app.page, Page::Album(_)) && t.track_number.is_some() => number(t.track_number),
            TableColumn::TrackNumber => number(Some(i as u32 + 1)),
            TableColumn::Title => {
                let title = one_line(song.title.clone(), 14.0).weight(Weight::Medium).color(if here { theme::accent() } else { theme::text() }).width(Fill);
                let names = if artist_below { column![title, quiet(song.artist.clone(), 12.5)] } else { column![title] };
                let play = button(container(icons::filled(if here && app.is_playing() { icons::PAUSE } else { icons::PLAY_ARROW }, thumb * 0.55).color(iced::Color::WHITE)).center(thumb))
                    .padding(0)
                    .style(move |_, _| button::Style { background: Some(theme::with_alpha(iced::Color::BLACK, 0.55).into()), border: iced::Border { radius: radius.into(), ..Default::default() }, ..Default::default() })
                    .on_press(if here { Message::PlayPause } else { Message::PlayFrom(app.page.clone(), Some(path.clone())) });
                row![hover(cover(app, &path, thumb, radius), play), names.width(Fill)].spacing(14).align_y(Center).into()
            }
            TableColumn::Artist => link(song.artist.clone(), 13.5, Page::Artist(song.artist.clone())),
            TableColumn::Album if song.album.is_empty() => space().into(),
            TableColumn::Album => link(song.album.clone(), 13.5, Page::Album(song.album.clone())),
            TableColumn::Genre if song.genre.is_empty() => space().into(),
            TableColumn::Genre => link(song.genre.clone(), 13.5, Page::Genre(song.genre.clone())),
            TableColumn::Year => number(t.year),
            TableColumn::DiscNumber => number(t.disc_number),
            TableColumn::Duration => quiet(t.duration_str(), 13.0).into(),
            TableColumn::Plays => number(Some(app.play_count(&path)).filter(|n| *n > 0)),
            TableColumn::DatePlayed => quiet(app.last_played(&path), 13.0).into(),
        };
        container(cell).width(width_of(c)).into()
    });

    let liked = app.is_liked(&path);
    let heart = |on: bool| if on { icons::filled(icons::FAVORITE, 17.0).color(theme::accent()) } else { icons::icon(icons::FAVORITE, 17.0).color(theme::subtext()) };
    let end: El<'a> = if liked { container(heart(true)).padding(6).into() } else { space().into() };
    let line = row(cells).push(container(end).width(64)).spacing(12).align_y(Center);
    let body = button(container(line).height(Fill).align_y(Center))
        .padding([0, 12])
        .height(row_height(app) - 2.0)
        .width(Fill)
        .style(theme::row(app.selected.contains(&path)))
        .on_press(Message::Click(path.clone()));

    // Shown while the pointer is on the row.
    let tools = row![
        space().width(Fill),
        button(heart(liked)).padding(6).style(theme::ghost).on_press(Message::Like(vec![path.clone()])),
        button(icons::icon(icons::MORE_VERT, 17.0).color(theme::subtext())).padding(6).style(theme::ghost).on_press(Message::OpenMenu(Menu::Songs(vec![path.clone()]))),
    ]
    .height(Fill)
    .align_y(Center);
    let tools = container(tools).padding(iced::Padding::ZERO.right(17)).height(row_height(app) - 2.0);
    let row: Element<'a, Message> = mouse_area(hover(body, tools)).on_right_press(Message::OpenMenu(Menu::Songs(vec![path]))).into();
    container(row).padding([1, 8]).into()
}

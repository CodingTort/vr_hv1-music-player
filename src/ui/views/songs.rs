//! Pages that are a list of songs: the whole library, an artist, an album, a
//! playlist, search results… Only the rows in view are built, so a library
//! of thousands scrolls like one of twenty.

use std::time::Duration;

use iced::font::Weight;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{button, column, container, hover, keyed_column, mouse_area, row, scrollable, space, stack};
use iced::{mouse, Alignment, Center, Fill, Length};

use super::{chip, collage, cover, group_cover, heading, icon_button, labelled, length_text, one_line, placeholder, quiet, El};
use crate::app::{count, App, Deed, Field, Menu, Message, Page, SongRef, Spot, What, LIST_ID};
use crate::library::models::same_name;
use crate::persist::{self, TableColumn};
use crate::playlist_io;
use crate::queue::is_unwanted;
use crate::stream;
use crate::ui::widgets::Grip;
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
        Page::Search if app.found_groups.is_empty() => 112.0,
        Page::Search => 184.0,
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

/// How far to scroll for the songs from YouTube, which are below the list.
pub fn to_youtube(app: &App) -> f32 {
    app.list.len().checked_sub(1).map_or(0.0, |last| row_span(app, last).1 + 28.0 - HEADINGS)
}

pub fn view(app: &App) -> El<'_> {
    if app.list.is_empty() {
        let mut all = column![header(app)];
        if app.wanted.is_empty() {
            all = all.push(container(empty(app)).center_x(Fill).padding([if app.page == Page::Search { 12 } else { 48 }, 24]));
        }
        let all = scrollable(all.push(below(app))).id(LIST_ID).height(Fill).width(Fill).direction(thin()).style(theme::scrollbar);
        return all.on_scroll(|v| Message::Scrolled(v.absolute_offset().y)).into();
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
    let list = column![header(app), headings(app, &columns), space().height(before), keyed_column(rows), space().height(after + 16.0), below(app)];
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
        let title = match app.query.trim() {
            "" => "Search".into(),
            q => format!("Results for “{q}”"),
        };
        let mut head = column![heading(title, 22.0), chips].spacing(14);
        if !app.found_groups.is_empty() {
            let groups = row(app.found_groups.iter().map(|p| found_group(app, p))).spacing(8);
            head = head.push(scrollable(groups).direction(Direction::Horizontal(Scrollbar::hidden())));
        }
        return container(head).padding(iced::Padding::from([0, 24]).top(22)).height(header_height(app)).into();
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
        Page::Twice => ("Library", "Songs you have twice".into(), icons::CONTENT_COPY),
        Page::Mix(n) => ("Made for you", n.clone(), icons::QUEUE_MUSIC),
        _ => ("Library", "Songs".into(), icons::LIBRARY_MUSIC),
    };
    let radius = theme::small_radius();
    let own = app.page.pictured().filter(|_| matches!(app.page, Page::Playlist(_))).and_then(|p| crate::pictures::own(&p));
    let picture: El<'_> = match (&app.page, app.group_of(&app.page), songs.first()) {
        _ if own.is_some() => cover(app, &own.unwrap_or_default(), size, radius),
        (Page::Mix(_), ..) => collage(app, songs, size, radius),
        (Page::Artist(_), Some(g), _) => group_cover(app, g, size, size / 2.0),
        (_, Some(g), _) => group_cover(app, g, size, radius),
        (Page::Artist(_) | Page::Album(_) | Page::Genre(_) | Page::Playlist(_), None, Some(s)) => cover(app, s.path(), size, radius),
        (Page::Liked | Page::Recent | Page::MostPlayed | Page::Twice | Page::Songs, ..) => container(icons::filled(glyph, size * 0.42).color(theme::on(theme::accent())))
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
        Page::Mix(n) => icon_button(icons::MORE_HORIZ, 20.0, "More", Some(Message::OpenMenu(Menu::Mix(n.clone())))),
        p @ (Page::Artist(_) | Page::Album(_) | Page::Genre(_)) => icon_button(icons::MORE_HORIZ, 20.0, "More", Some(Message::OpenMenu(Menu::Group(p.clone())))),
        _ => space().into(),
    };
    let releases: El<'_> = match &app.page {
        Page::Artist(n) if app.cfg.look_up && small => icon_button(icons::ALBUM, 20.0, "Everything they brought out", Some(Message::Go(Page::Releases(n.clone())))),
        Page::Artist(n) if app.cfg.look_up => labelled(icons::ALBUM, "All releases", theme::secondary, Message::Go(Page::Releases(n.clone()))),
        _ => space().into(),
    };
    let buttons: El<'_> = if songs.is_empty() {
        more
    } else {
        row![
            labelled(icons::PLAY_ARROW, "Play", theme::primary, Message::PlayFrom(app.page.clone(), None)),
            labelled(icons::SHUFFLE, "Shuffle", theme::secondary, Message::ShufflePage(app.page.clone())),
            releases,
            more,
        ]
        .spacing(10)
        .align_y(Center)
        .into()
    };
    let kind: El<'_> = if small { space().into() } else { quiet(kind, 12.5).into() };
    let text = column![kind, heading(name, if small { 22.0 } else { 34.0 }).width(Fill), quiet(about, 13.5), space().height(8), buttons].spacing(2).width(Fill);
    banner(app, picture, text.into())
}

/// The top of a page about something: its picture, and what it is.
pub fn banner<'a>(app: &App, picture: El<'a>, text: El<'a>) -> El<'a> {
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
        Page::Search => (icons::SEARCH, "Nothing in your music", ""),
        Page::Liked => (icons::FAVORITE, "No liked songs yet", "Press the heart next to a song you love."),
        Page::Recent | Page::MostPlayed => (icons::HISTORY, "Nothing played yet", "Songs you play show up here."),
        Page::Twice => (icons::CHECK_CIRCLE, "Every song is there only once", ""),
        Page::Playlist(_) => (icons::PLAYLIST_ADD, "This playlist is empty", "Right-click a song and choose “Add to playlist”."),
        _ => (icons::LIBRARY_MUSIC, "No music here yet", "Add songs from YouTube, or choose your music folder in the settings."),
    };
    let mut c = column![icons::icon(glyph, 44.0).color(theme::overlay0()), heading(say, 17.0), quiet(more, 13.5)].spacing(8).align_x(Center);
    if app.page == Page::Search {
        return row![icons::icon(glyph, 22.0).color(theme::overlay0()), quiet(say, 14.0)].spacing(10).align_y(Center).into();
    }
    if app.scanned && app.page == Page::Songs {
        c = c.push(space().height(8)).push(labelled(icons::ADD, "Add music", theme::primary, Message::OpenYoutube));
    }
    c.into()
}

// ── Searching ─────────────────────────────────────────────────────────────────

/// An artist, album or playlist for the words in the search box.
fn found_group<'a>(app: &'a App, page: &'a Page) -> El<'a> {
    const SIZE: f32 = 44.0;
    let (name, kind) = match page {
        Page::Artist(n) => (n, "Artist"),
        Page::Album(n) => (n, "Album"),
        Page::Playlist(n) => (n, "Playlist"),
        _ => return space().into(),
    };
    let radius = if kind == "Artist" { SIZE / 2.0 } else { theme::small_radius().min(8.0) };
    let picture = match app.group_of(page) {
        Some(g) => group_cover(app, g, SIZE, radius),
        None => placeholder(icons::QUEUE_MUSIC, SIZE, radius),
    };
    let names = column![one_line(name.clone(), 13.5).weight(Weight::Medium), quiet(kind, 12.0)];
    let body = row![picture, container(names).max_width(170)].spacing(10).align_y(Center);
    button(body).padding(iced::Padding::from([6, 14]).left(6)).style(theme::secondary).on_press(Message::Go(page.clone())).into()
}

/// Below what the library has: what a playlist is still waiting for, and what
/// YouTube has.
fn below(app: &App) -> El<'_> {
    if !app.wanted.is_empty() {
        return wanted(app);
    }
    let look = |says: String, key: &'static str, then: Message| {
        let look = button(row![icons::filled(icons::SMART_DISPLAY, 20.0).color(theme::accent()), one_line(says, 14.0).weight(Weight::Medium), quiet(key, 12.5)].spacing(12).align_y(Center));
        container(look.padding([10, 16]).style(theme::secondary).on_press(then)).padding([0, 16])
    };
    if let Page::Artist(name) = &app.page {
        return container(look(format!("More from {name} on YouTube"), "", Message::MoreFrom(name.clone()))).padding(iced::Padding::from([0, 8]).top(20).bottom(24)).into();
    }
    let query = app.query.trim();
    if app.page != Page::Search || query.is_empty() {
        return space().into();
    }
    let head = |more: El<'static>| row![heading("From YouTube", 19.0).width(Fill), more].align_y(Center).padding(iced::Padding::from([0, 16]).bottom(8)).height(44);
    let found = &app.found;
    let list: El<'_> = if found.query != query {
        look(format!("Look for “{query}” on YouTube"), "Enter", Message::LookOnYoutube).into()
    } else if found.searching {
        column![head(space().into()), container(quiet("Looking…", 13.5)).padding([4, 16])].into()
    } else if let Some(tools) = super::tools(app) {
        tools
    } else if let Some(e) = &found.error {
        column![head(space().into()), container(super::text(e.as_str()).size(13).color(theme::red())).padding([4, 16])].into()
    } else if found.songs.is_empty() {
        column![head(space().into()), container(quiet("Nothing there either. Try other words.", 13.5)).padding([4, 16])].into()
    } else {
        let hint = quiet("Click to listen. Add what you want to keep.", 12.5);
        column![head(hint.into()), column(found.songs.iter().map(|s| guest_row(app, s)))].into()
    };
    container(list).padding(iced::Padding::from([0, 8]).top(20).bottom(24)).into()
}

/// The songs of a playlist from elsewhere that the library doesn't have.
fn wanted(app: &App) -> El<'_> {
    const ROW: f32 = 56.0;
    let head = column![heading("Not in your music yet", 19.0), quiet("Click to listen. What you add goes to its place in this playlist.", 12.5)].spacing(3);
    // Only the rows that are seen are made.
    let start = if app.list.is_empty() { header_height(app) } else { to_youtube(app) } + 60.0;
    let seen = |y: f32| (((y - start) / ROW).max(0.0) as usize).min(app.wanted.len());
    let (from, to) = (seen(app.scroll - 300.0), seen(app.scroll + list_height(app) + 300.0));
    let rows = app.wanted[from..to].iter().enumerate().map(|(i, row)| (from + i, wanted_row(app, row)));
    let rows = column![space().height(from as f32 * ROW), keyed_column(rows), space().height((app.wanted.len() - to) as f32 * ROW)];
    container(column![container(head).padding([0, 16]).height(52), rows]).padding(iced::Padding::from([0, 8]).top(20).bottom(24)).into()
}

fn wanted_row<'a>(app: &'a App, wanted: &'a playlist_io::Row) -> El<'a> {
    let song = stream::of_row(wanted);
    let path = song.as_ref().map(|s| s.path().to_path_buf());
    let here = path.as_ref().is_some_and(|p| app.is_current(p));
    let radius = theme::small_radius().min(8.0);
    let picture = match &path {
        Some(p) => cover(app, p, 44.0, radius),
        None => placeholder(icons::MUSIC_NOTE, 44.0, radius),
    };
    let title = if wanted.title.is_empty() { &wanted.id } else { &wanted.title };
    let names = column![one_line(title.as_str(), 14.0).weight(Weight::Medium).color(if here { theme::accent() } else { theme::text() }).width(Fill), quiet(wanted.artist.as_str(), 12.5)].width(Fill);
    let doing = match &path {
        None if app.looking.contains(wanted) => "Looking…",
        Some(_) if here && app.waiting => "Loading…",
        Some(p) if app.coming.as_ref().is_some_and(|s| s.path() == p) => "Loading…",
        Some(p) if app.keeping.contains(p) => "Adding…",
        _ => "",
    };
    let add: El<'a> = match doing {
        "" => icon_button(icons::ADD, 19.0, "Add to your music", Some(Message::Wanted(wanted.clone(), Deed::Keep))),
        doing => quiet(doing, 12.5).into(),
    };
    let forget = icon_button(icons::CLOSE, 17.0, "Take it off this list", Some(Message::Wanted(wanted.clone(), Deed::Forget)));
    let time = if wanted.secs > 0 { format!("{}:{:02}", wanted.secs / 60, wanted.secs % 60) } else { String::new() };
    let body = row![picture, names, quiet(time, 13.0), add, forget].spacing(14).align_y(Center).height(Fill);
    let play = if here && !app.waiting { Message::PlayPause } else { Message::Wanted(wanted.clone(), Deed::Play) };
    let body = button(body).padding([0, 12]).height(56).width(Fill).style(theme::row(false)).on_press(play);
    // (Rows with keys have to stay the same kind of widget.)
    let body = mouse_area(body);
    match path {
        Some(p) => body.on_right_press(Message::OpenMenu(Menu::Songs(vec![p]))).into(),
        None => body.into(),
    }
}

/// A song that plays from YouTube, or gets added to the library.
pub fn guest_row<'a>(app: &'a App, song: &SongRef) -> El<'a> {
    let path = song.path().to_path_buf();
    let here = app.is_current(&path);
    let own = !stream::is_guest(&path) || app.own(&path).is_some();
    let names = column![one_line(song.title.clone(), 14.0).weight(Weight::Medium).color(if here { theme::accent() } else { theme::text() }).width(Fill), quiet(song.artist.clone(), 12.5)].width(Fill);
    let end: El<'a> = if here && app.waiting || app.coming.as_ref().is_some_and(|s| s.path() == path) {
        quiet("Loading…", 12.5).into()
    } else if app.keeping.contains(&path) {
        quiet("Adding…", 12.5).into()
    } else if own {
        super::hint(container(icons::filled(icons::CHECK_CIRCLE, 19.0).color(theme::green())).padding(7), "In your music")
    } else {
        icon_button(icons::ADD, 19.0, "Add to your music", Some(Message::Keep(path.clone(), false)))
    };
    let more = icon_button(icons::MORE_VERT, 17.0, "More", Some(Message::OpenMenu(Menu::Songs(vec![path.clone()]))));
    let body = row![cover(app, &path, 44.0, theme::small_radius().min(8.0)), names, quiet(song.track.duration_str(), 13.0), end, more].spacing(14).align_y(Center).height(Fill);
    let play = if here && !app.waiting { Message::PlayPause } else { Message::PlayGuest(song.clone()) };
    mouse_area(button(body).padding([0, 12]).height(56).width(Fill).style(theme::row(false)).on_press(play)).on_right_press(Message::OpenMenu(Menu::Songs(vec![path]))).into()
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
    let color = match () {
        _ if here => theme::accent(),
        _ if is_unwanted(song) => theme::overlay0(),
        _ => theme::text(),
    };

    let cells = columns.iter().map(|&c| -> El<'a> {
        let number = |n: Option<u32>| quiet(n.map(|n| n.to_string()).unwrap_or_default(), 13.0).into();
        let cell: El<'a> = match c {
            TableColumn::TrackNumber if here => icons::filled(icons::GRAPHIC_EQ, 18.0).color(theme::accent()).into(),
            TableColumn::TrackNumber if matches!(app.page, Page::Album(_)) && t.track_number.is_some() => number(t.track_number),
            TableColumn::TrackNumber => number(Some(i as u32 + 1)),
            TableColumn::Title => {
                let title = one_line(song.title.clone(), 14.0).weight(Weight::Medium).color(color).width(Fill);
                // Found by its lyrics: the line says why it is here.
                let line = app.lines.get(&path).filter(|_| app.page == Page::Search && !small);
                let names = match line {
                    Some(line) => column![title, quiet(format!("“{line}”"), 12.5)],
                    None if artist_below => column![title, quiet(song.artist.clone(), 12.5)],
                    None => column![title],
                };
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
    let row = mouse_area(hover(body, tools)).on_right_press(Message::OpenMenu(Menu::Songs(vec![path.clone()])));
    let (spot, mark) = app.spot(Spot::Row(i));
    Grip::new(container(row).padding([1, 8]), Some(Message::Lift(What::Songs(vec![path], Spot::Row(i))))).spot(spot, mark).into()
}

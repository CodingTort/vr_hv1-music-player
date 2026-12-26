//! Menus that open at the pointer.

use iced::font::Weight;
use iced::widget::{button, column, container, opaque, pin, row, scrollable, space, stack};
use iced::{Center, Fill, Point};

use super::{one_line, quiet, scrim, songs::thin, text, El};
use crate::app::{count, shows_cover, App, Dialog, Menu, Message, Page, Set, VideoState};
use crate::persist::{self, TableColumn};
use crate::ui::{icons, theme};

const WIDTH: f32 = 252.0;
const ENTRY: f32 = 36.0;

enum Entry {
    Item(char, String, Message),
    /// Asked about again before it happens, and shown in red.
    Danger(char, String, Message),
    Line,
    Title(String),
}

pub fn view<'a>(app: &'a App, menu: &'a Menu, at: Point) -> El<'a> {
    let (content, height) = match menu {
        Menu::Columns => columns(app),
        Menu::Quality => quality(app),
        _ => list(entries(app, menu)),
    };
    let height = (height + 14.0).min(app.window.height - 16.0);
    let x = at.x.min(app.window.width - WIDTH - 8.0).max(8.0);
    let y = at.y.min(app.window.height - height - 8.0).max(8.0);
    let menu = container(scrollable(content).direction(thin()).style(theme::scrollbar)).padding(6).width(WIDTH).max_height(height).style(theme::popup);
    stack![scrim(Message::CloseMenu, false), pin(opaque(menu)).x(x).y(y)].into()
}

fn list<'a>(entries: Vec<Entry>) -> (El<'a>, f32) {
    let mut height = 0.0;
    let mut items = column![];
    for e in entries {
        let (el, h) = draw(e);
        items = items.push(el);
        height += h;
    }
    (items.into(), height)
}

fn draw<'a>(e: Entry) -> (El<'a>, f32) {
    let entry = |glyph, label: String, message, color| {
        let line = row![icons::icon(glyph, 18.0).color(color), one_line(label, 13.5).color(color).width(Fill)].spacing(12).align_y(Center).height(Fill);
        (button(line).padding([0, 10]).height(ENTRY).width(Fill).style(theme::row(false)).on_press(message).into(), ENTRY)
    };
    match e {
        Entry::Item(g, l, m) => entry(g, l, m, theme::text()),
        Entry::Danger(g, l, m) => entry(g, l, m, theme::red()),
        Entry::Line => (container(container(space()).width(Fill).height(1).style(theme::fill(theme::tint(0.1), 0.0))).padding([4, 6]).into(), 9.0),
        Entry::Title(t) => (container(one_line(t, 12.5).weight(Weight::Semibold).color(theme::subtext())).padding([6, 10]).into(), 29.0),
    }
}

fn entries(app: &App, menu: &Menu) -> Vec<Entry> {
    use Entry::{Danger, Item, Line, Title};
    let item = |g, l: &str, m| Item(g, l.to_string(), m);
    match menu {
        Menu::Songs(paths) => {
            let first = paths.first().and_then(|p| app.song(p));
            let all_liked = paths.iter().all(|p| app.is_liked(p));
            let mut e = Vec::new();
            if paths.len() > 1 {
                e.push(Title(count(paths.len(), "song", "songs")));
            }
            e.push(item(icons::PLAYLIST_PLAY, "Play next", Message::PlayNext(paths.clone())));
            e.push(item(icons::QUEUE_MUSIC, "Add to queue", Message::Enqueue(paths.clone())));
            e.push(item(icons::PLAYLIST_ADD, "Add to playlist…", Message::AskAdd(paths.clone())));
            e.push(item(icons::FAVORITE, if all_liked { "Unlike" } else { "Like" }, Message::Like(paths.clone())));
            if let Page::Playlist(name) = &app.page {
                e.push(item(icons::REMOVE, "Remove from this playlist", Message::RemoveFrom(name.clone(), paths.clone())));
            }
            e.push(Line);
            if let (1, Some(s)) = (paths.len(), first) {
                e.push(item(icons::ARTIST, "Go to artist", Message::Go(Page::Artist(s.artist.clone()))));
                if !s.album.is_empty() {
                    e.push(item(icons::ALBUM, "Go to album", Message::Go(Page::Album(s.album.clone()))));
                }
                if app.is_current(s.path()) {
                    e.push(item(icons::REFRESH, "Look for the lyrics again", Message::LyricsReload));
                }
                e.push(item(icons::FOLDER_OPEN, "Open its folder", Message::OpenFolder(s.path().to_path_buf())));
                if let Some(id) = &s.track.yt_id {
                    e.push(item(icons::LINK, "Copy YouTube link", Message::CopyLink(format!("https://www.youtube.com/watch?v={id}"))));
                }
            }
            e.push(item(icons::EDIT, "Edit details…", Message::EditTags(paths.clone())));
            e.push(Line);
            e.push(Danger(icons::DELETE, "Delete…".into(), Message::AskDelete(paths.clone())));
            e
        }
        Menu::Group(page) => {
            let paths: Vec<_> = app.songs_of(page).iter().map(|s| s.path().to_path_buf()).collect();
            let mut e = vec![
                item(icons::PLAY_ARROW, "Play", Message::PlayFrom(page.clone(), None)),
                item(icons::SHUFFLE, "Shuffle", Message::ShufflePage(page.clone())),
                item(icons::PLAYLIST_PLAY, "Play next", Message::PlayNext(paths.clone())),
                item(icons::QUEUE_MUSIC, "Add to queue", Message::Enqueue(paths.clone())),
                item(icons::PLAYLIST_ADD, "Add to playlist…", Message::AskAdd(paths.clone())),
                Line,
                item(icons::EDIT, "Edit details…", Message::EditTags(paths)),
            ];
            if let Page::Artist(name) = page {
                if shows_cover(name) && app.cfg.look_up {
                    e.push(item(icons::ARTIST, "Show their own picture", Message::ShowCover(name.clone(), false)));
                } else if app.group_of(page).and_then(|g| g.picture.as_ref()).is_some_and(|p| p.is_here()) {
                    e.push(item(icons::IMAGE, "Show a song's cover instead", Message::ShowCover(name.clone(), true)));
                }
            }
            if matches!(page, Page::Artist(_) | Page::Album(_)) {
                e.push(item(icons::VISIBILITY_OFF, "Hide from this list", Message::Hide(page.clone())));
            }
            if page.album_or_genre().is_some() {
                e.push(Line);
                e.push(Danger(icons::DELETE, "Delete…".into(), Message::OpenDialog(Dialog::DeleteGroup(page.clone()))));
            }
            e
        }
        Menu::Playlist(name) => {
            let page = Page::Playlist(name.clone());
            vec![
                item(icons::PLAY_ARROW, "Play", Message::PlayFrom(page.clone(), None)),
                item(icons::SHUFFLE, "Shuffle", Message::ShufflePage(page)),
                Line,
                item(icons::EDIT, "Rename…", Message::AskRename(name.clone())),
                item(icons::UPLOAD, "Save as a file…", Message::Export(name.clone())),
                item(icons::SMART_TOY, "Send to the Discord bot", Message::SendToBot(name.clone())),
                Line,
                Danger(icons::DELETE, "Delete…".into(), Message::AskDeletePlaylist(name.clone())),
            ]
        }
        Menu::Playlists => vec![
            item(icons::ADD, "New playlist…", Message::AskNew(Vec::new())),
            item(icons::DOWNLOAD, "Open a playlist file…", Message::Import),
            item(icons::SMART_TOY, "Get the Discord bot's queue", Message::GetFromBot),
        ],
        Menu::Columns | Menu::Quality => Vec::new(),
    }
}

/// An entry with a mark when it is on.
fn check<'a>(on: bool, label: String, message: Message) -> El<'a> {
    let mark: El<'a> = if on { icons::icon(icons::CHECK, 18.0).color(theme::accent()).into() } else { space().width(18).into() };
    button(row![mark, one_line(label, 13.5).width(Fill)].spacing(12).align_y(Center).height(Fill)).padding([0, 10]).height(ENTRY).width(Fill).style(theme::row(false)).on_press(message).into()
}

fn columns(app: &App) -> (El<'_>, f32) {
    let shown = persist::get(|db| db.table_columns.clone());
    let mut items = column![container(quiet("Columns", 12.5)).padding([6, 10])];
    let others = TableColumn::all().iter().filter(|c| !shown.contains(c));
    for &c in shown.iter().chain(others) {
        let on = shown.contains(&c);
        let label = if c == TableColumn::TrackNumber { "Number" } else { c.label() };
        let mut line = row![check(on, label.into(), Message::ToggleColumn(c))].align_y(Center);
        if on {
            let step = |glyph, left| button(icons::icon(glyph, 16.0)).padding(6).style(theme::ghost).on_press(Message::MoveColumn(c, left));
            line = line.push(step(icons::KEYBOARD_ARROW_UP, true)).push(step(icons::KEYBOARD_ARROW_DOWN, false));
        }
        items = items.push(line);
    }
    let line = draw(Entry::Line).0;
    items = items.push(line).push(check(app.grouped, "Group by album".into(), Message::GroupByAlbum));
    (items.into(), 29.0 + 9.0 + ENTRY * (TableColumn::all().len() + 1) as f32)
}

fn quality(app: &App) -> (El<'_>, f32) {
    let VideoState::Ready(info) = &app.video else {
        return (container(text("No video is open").size(13)).padding(10).into(), 40.0);
    };
    let now = app.cfg.video_quality;
    let picked = crate::video::pick(&info.formats, now, app.video_height()).map(|f| f.label());
    let auto = match (&picked, now) {
        (Some(p), 0) => format!("Auto ({p})"),
        _ => "Auto".to_string(),
    };
    let mut items = column![container(quiet("Video quality", 12.5)).padding([6, 10]), check(now == 0, auto, Message::Set(Set::VideoQuality(0)))];
    for f in &info.formats {
        let on = now != 0 && picked.as_deref() == Some(&f.label());
        items = items.push(check(on, f.label(), Message::Set(Set::VideoQuality(f.quality))));
    }
    (items.into(), 29.0 + ENTRY * (info.formats.len() + 1) as f32)
}

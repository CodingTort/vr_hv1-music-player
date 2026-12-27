//! Menus that open at the pointer.

use std::time::{Duration, Instant};

use iced::font::Weight;
use iced::widget::{button, column, container, opaque, pin, row, scrollable, slider, space, stack, text_input};
use iced::{Center, Color, Fill, Point};

use super::{one_line, quiet, scrim, songs::thin, text, El};
use crate::app::{count, shows_cover, App, ColorOf, Dialog, Menu, Message, Page, Section, Set, Shown, Sleep, VideoState};
use crate::lyrics::Lyrics;
use crate::persist::{self, TableColumn};
use crate::queue::{is_unwanted, is_unwanted_artist};
use crate::stream;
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
        Menu::Sound => sound(app),
        Menu::Color(which) => color(app, *which),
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
        Menu::Songs(paths) if matches!(&paths[..], [p] if stream::is_guest(p)) => {
            let path = paths[0].clone();
            let mut e = vec![
                item(icons::PLAYLIST_PLAY, "Play next", Message::PlayNext(paths.clone())),
                item(icons::QUEUE_MUSIC, "Add to queue", Message::Enqueue(paths.clone())),
                item(icons::GRAPHIC_EQ, "Play songs like this", Message::Radio(path.clone())),
                Line,
            ];
            if app.own(&path).is_none() {
                e.push(item(icons::ADD, "Add to your music", Message::Keep(path.clone(), false)));
                e.push(item(icons::FAVORITE, "Add and like", Message::Keep(path.clone(), true)));
            }
            if let Some(s) = app.guest(&path) {
                e.push(item(icons::ARTIST, "More from this artist", Message::Go(Page::Artist(s.artist.clone()))));
                e.push(item(icons::BLOCK, "Don't play this artist", Message::Unwanted(Vec::new(), Some(s.artist.clone()), true)));
            }
            if let Some(id) = stream::id_of(&path) {
                e.push(item(icons::LINK, "Copy YouTube link", Message::CopyLink(format!("https://www.youtube.com/watch?v={id}"))));
            }
            e
        }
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
                if s.track.yt_id.is_some() {
                    e.push(item(icons::GRAPHIC_EQ, "Play songs like this", Message::Radio(s.path().to_path_buf())));
                }
                e.push(item(icons::ARTIST, "Go to artist", Message::Go(Page::Artist(s.artist.clone()))));
                if !s.album.is_empty() {
                    e.push(item(icons::ALBUM, "Go to album", Message::Go(Page::Album(s.album.clone()))));
                }
                if app.is_current(s.path()) {
                    e.push(item(icons::LYRICS, "Other lyrics…", Message::OtherLyrics));
                }
                e.push(item(icons::FOLDER_OPEN, "Open its folder", Message::OpenFolder(s.path().to_path_buf())));
                if let Some(id) = &s.track.yt_id {
                    e.push(item(icons::LINK, "Copy YouTube link", Message::CopyLink(format!("https://www.youtube.com/watch?v={id}"))));
                }
            }
            e.push(item(icons::EDIT, "Edit details…", Message::EditTags(paths.clone())));
            if paths.iter().all(|p| app.song(p).is_some_and(|s| is_unwanted(s))) {
                let artist = first.filter(|s| is_unwanted_artist(&s.artist)).map(|s| s.artist.clone());
                e.push(item(icons::BLOCK, "Play this again", Message::Unwanted(paths.clone(), artist, false)));
            } else {
                e.push(item(icons::BLOCK, if paths.len() == 1 { "Don't play this song" } else { "Don't play these songs" }, Message::Unwanted(paths.clone(), None, true)));
            }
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
                let off = is_unwanted_artist(name);
                e.push(item(icons::BLOCK, if off { "Play this artist again" } else { "Don't play this artist" }, Message::Unwanted(Vec::new(), Some(name.clone()), !off)));
                if shows_cover(name) && app.cfg.look_up {
                    e.push(item(icons::ARTIST, "Show their own picture", Message::ShowCover(name.clone(), false)));
                } else if app.group_of(page).and_then(|g| g.picture.as_ref()).is_some_and(|p| p.is_here()) {
                    e.push(item(icons::IMAGE, "Show a song's cover instead", Message::ShowCover(name.clone(), true)));
                }
            }
            e.extend(own_picture(page));
            if matches!(page, Page::Artist(_) | Page::Album(_)) {
                e.push(item(icons::VISIBILITY_OFF, "Hide from this list", Message::Hide(page.clone())));
            }
            if page.album_or_genre().is_some() {
                e.push(Line);
                e.push(Danger(icons::DELETE, "Delete…".into(), Message::OpenDialog(Dialog::DeleteGroup(page.clone()))));
            }
            e
        }
        Menu::Mix(name) => {
            let page = Page::Mix(name.clone());
            let paths: Vec<_> = app.songs_of(&page).iter().map(|s| s.path().to_path_buf()).collect();
            vec![
                item(icons::PLAY_ARROW, "Play", Message::PlayFrom(page.clone(), None)),
                item(icons::SHUFFLE, "Shuffle", Message::ShufflePage(page)),
                item(icons::PLAYLIST_PLAY, "Play next", Message::PlayNext(paths.clone())),
                item(icons::QUEUE_MUSIC, "Add to queue", Message::Enqueue(paths)),
                Line,
                item(icons::SAVE, "Keep it as a playlist…", Message::KeepMix(name.clone())),
            ]
        }
        Menu::Playlist(name) => {
            let page = Page::Playlist(name.clone());
            let mut e = vec![
                item(icons::PLAY_ARROW, "Play", Message::PlayFrom(page.clone(), None)),
                item(icons::SHUFFLE, "Shuffle", Message::ShufflePage(page.clone())),
                Line,
                item(icons::EDIT, "Rename…", Message::AskRename(name.clone())),
            ];
            e.extend(own_picture(&page));
            e.extend([
                item(icons::UPLOAD, "Save as a file…", Message::Export(name.clone())),
                item(icons::SMART_TOY, "Send to the Discord bot", Message::SendToBot(name.clone())),
                Line,
                Danger(icons::DELETE, "Delete…".into(), Message::AskDeletePlaylist(name.clone())),
            ]);
            e
        }
        Menu::Playlists => vec![
            item(icons::ADD, "New playlist…", Message::AskNew(Vec::new())),
            item(icons::DOWNLOAD, "Open a playlist file…", Message::Import),
            item(icons::SMART_TOY, "Get the Discord bot's queue", Message::GetFromBot),
        ],
        Menu::Words { line, heard } => {
            let Some((path, sheet)) = app.current.as_ref().and_then(|s| Some((s.path(), app.book.sheet(s.path())?))) else { return Vec::new() };
            let (Lyrics::Synced(lines) | Lyrics::Plain(lines)) = &sheet.lyrics else { return Vec::new() };
            let Some(words) = lines.get(*line) else { return Vec::new() };
            let mut e = vec![
                item(icons::IMAGE, "Share as a picture…", Message::Share(Shown::Words(path.to_path_buf(), *line, 1))),
                item(icons::CONTENT_COPY, "Copy this line", Message::CopyLink(words.text.clone())),
            ];
            if sheet.lyrics.is_synced() {
                e.extend([Line, item(icons::SCHEDULE, "It is being sung right now", Message::LyricsSyncLine(words.time, *heard))]);
            }
            e
        }
        Menu::Columns | Menu::Quality | Menu::Sound | Menu::Color(_) => Vec::new(),
    }
}

/// Chooses a picture for a page, or goes back to the usual one.
fn own_picture(page: &Page) -> Vec<Entry> {
    let mut entries = vec![Entry::Item(icons::IMAGE, "Choose a picture…".into(), Message::PickPicture(page.clone()))];
    if page.pictured().and_then(|p| crate::pictures::own(&p)).is_some() {
        entries.push(Entry::Item(icons::HISTORY, "Back to the usual picture".into(), Message::UsualPicture(page.clone())));
    }
    entries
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

/// Where the sound goes, the equaliser, and when to stop for the night.
fn sound(app: &App) -> (El<'_>, f32) {
    let mut items = column![container(quiet("Play on", 12.5)).padding([6, 10]), check(app.cfg.output.is_empty(), "The system's usual output".into(), Message::Set(Set::Output(String::new())))];
    for (id, name) in &app.outputs {
        items = items.push(check(app.cfg.output == *id, name.clone(), Message::Set(Set::Output(id.clone()))));
    }
    let preset = if app.cfg.equalizer { crate::audio::dsp::preset_name(&app.cfg.equalizer_bands) } else { "Off" };
    let line = || draw(Entry::Line).0;
    let more = button(row![icons::icon(icons::TUNE, 18.0), one_line("Equaliser", 13.5).width(Fill), quiet(preset, 12.5)].spacing(12).align_y(Center).height(Fill));
    items = items.push(line()).push(more.padding([0, 10]).height(ENTRY).width(Fill).style(theme::row(false)).on_press(Message::Go(Page::Settings(Section::Sound))));

    items = items.push(line()).push(container(quiet("Stop the music", 12.5)).padding([6, 10])).push(check(app.sleep.is_none(), "Don't stop".into(), Message::SetSleep(None)));
    let set = match app.sleep {
        Some(Sleep::At(at)) => at.saturating_duration_since(Instant::now()).as_secs().div_ceil(60),
        _ => 0,
    };
    if set > 0 {
        items = items.push(check(true, format!("In {}", minutes(set)), Message::CloseMenu));
    }
    for m in [15, 30, 45, 60, 90] {
        items = items.push(check(false, format!("In {}", minutes(m)), Message::SetSleep(Some(Sleep::At(Instant::now() + Duration::from_secs(m * 60))))));
    }
    items = items.push(check(app.sleep == Some(Sleep::EndOfSong), "After this song".into(), Message::SetSleep(Some(Sleep::EndOfSong))));
    let entries = app.outputs.len() + 9 + (set > 0) as usize;
    (items.into(), 2.0 * 29.0 + 2.0 * 9.0 + ENTRY * entries as f32)
}

/// Makes a colour: which one, how strong and how bright.
fn color(app: &App, which: ColorOf) -> (El<'_>, f32) {
    let [h, s, v] = app.picking;
    let bar = |name: &'static str, colors: &[Color], most: f32, now: f32, set: fn([f32; 3], f32) -> [f32; 3]| {
        let hsv = app.picking;
        let slide = slider(0.0..=most, now, move |x| Message::Set(Set::Hsv(which, set(hsv, x)))).step(most / 200.0).height(18).style(theme::bare_slider);
        column![quiet(name, 12.0), stack![container(space()).width(Fill).height(18).style(theme::across(colors, 9.0)), slide]].spacing(6)
    };
    let hues: [Color; 7] = std::array::from_fn(|i| theme::from_hsv([i as f32 * 60.0, 0.85, 1.0]));
    let shown = container(space()).width(Fill).height(44).style(theme::fill(theme::from_hsv(app.picking), theme::small_radius()));
    let text = which.text(&app.cfg);
    let text = if text.starts_with('#') { text } else { String::new() };
    let field = text_input("#rrggbb", &text).on_input(move |v| Message::Set(Set::Color(which, v))).font(icons::ui(Weight::Normal)).size(13).padding([8, 12]).style(theme::input);
    let all = column![
        shown,
        bar("Colour", &hues, 360.0, h, |[_, s, v], h| [h, s, v]),
        bar("Strength", &[theme::from_hsv([h, 0.0, v]), theme::from_hsv([h, 1.0, v])], 1.0, s, |[h, _, v], s| [h, s, v]),
        bar("Brightness", &[Color::BLACK, theme::from_hsv([h, s, 1.0])], 1.0, v, |[h, s, _], v| [h, s, v]),
        field,
    ];
    (all.spacing(14).padding(10).into(), 44.0 + 3.0 * 42.0 + 36.0 + 4.0 * 14.0 + 20.0)
}

fn minutes(m: u64) -> String {
    match m {
        60 => "1 hour".into(),
        90 => "1½ hours".into(),
        m => count(m as usize, "minute", "minutes"),
    }
}

//! Dialogs: playlists, deleting, song details, adding from YouTube, and the
//! list of shortcuts.

use iced::font::Weight;
use iced::widget::{button, checkbox, column, container, image, mouse_area, opaque, row, scrollable, space, stack, text_input};
use iced::{Center, ContentFit, Element, Fill, Length};

use super::share::MOST_LINES;
use super::songs::thin;
use super::{heading, icon_button, one_line, placeholder, quiet, scrim, text, El};
use crate::app::{count, App, Dialog, KeyEditor, Message, OtherLyrics, Page, PlaylistDialog, Set, Shown, Tag, TagEditor, YtSearch, DIALOG_ID, TAGS};
use crate::catalog::Kind;
use crate::defaults::Part;
use crate::persist;
use crate::ui::{icons, keys, theme};

pub fn view<'a>(app: &'a App, dialog: &'a Dialog) -> El<'a> {
    let (width, content): (f32, El<'a>) = match dialog {
        Dialog::Playlist(d) => (420.0, playlist(app, d)),
        Dialog::Delete(paths) => (440.0, delete(app, paths)),
        Dialog::DeleteGroup(page) => (500.0, delete_group(app, page)),
        Dialog::Tags(d) => (520.0, tags(d)),
        Dialog::Youtube(d) => (940.0, youtube(app, d)),
        Dialog::Shortcuts(editor) => (740.0, shortcuts(app, editor)),
        Dialog::ForgetHistory => (440.0, forget()),
        Dialog::Lyrics(d) => (640.0, lyrics(app, d)),
        Dialog::Share(what, picture) => (460.0, share(app, what, picture.as_ref().map(|(shown, _)| shown))),
    };
    let window = container(content).padding(22).width(width).max_height(app.window.height - 32.0).style(theme::popup);
    stack![scrim(Message::CloseDialog, true), container(opaque(window)).center(Fill).padding(16)].into()
}

fn title<'a>(s: impl Into<String>) -> El<'a> {
    row![heading(s, 19.0).width(Fill), icon_button(icons::CLOSE, 18.0, "Close (Esc)", Some(Message::CloseDialog))].align_y(Center).into()
}

type ButtonStyle = fn(&iced::Theme, button::Status) -> button::Style;

fn action<'a>(label: &'a str, style: ButtonStyle, message: Option<Message>) -> El<'a> {
    button(text(label).size(14).font(icons::ui(Weight::Semibold))).padding([9, 20]).style(style).on_press_maybe(message).into()
}

fn buttons<'a>(main: El<'a>) -> El<'a> {
    row![space().width(Fill), action("Cancel", theme::secondary, Some(Message::CloseDialog)), main].spacing(10).into()
}

fn field<'a>(hint: &str, value: &'a str) -> text_input::TextInput<'a, Message> {
    text_input(hint, value).font(icons::font_for(value, Weight::Normal)).size(14).padding([10, 12]).style(theme::input)
}

// ── Playlists ─────────────────────────────────────────────────────────────────

fn playlist<'a>(app: &'a App, d: &'a PlaylistDialog) -> El<'a> {
    match d {
        PlaylistDialog::New { name, songs } => {
            let about = if songs.is_empty() { "You can add songs to it afterwards.".into() } else { format!("Starts with {}.", count(songs.len(), "song", "songs")) };
            column![
                title("New playlist"),
                field("Name", name).id(DIALOG_ID).on_input(Message::PlaylistName).on_submit(Message::PlaylistSubmit),
                quiet(about, 13.0),
                buttons(action("Create", theme::primary, (!name.trim().is_empty()).then_some(Message::PlaylistSubmit))),
            ]
        }
        PlaylistDialog::Rename { name, .. } => column![
            title("Rename playlist"),
            field("Name", name).id(DIALOG_ID).on_input(Message::PlaylistName).on_submit(Message::PlaylistSubmit),
            buttons(action("Rename", theme::primary, (!name.trim().is_empty()).then_some(Message::PlaylistSubmit))),
        ],
        PlaylistDialog::Delete { name } => column![
            title(format!("Delete “{name}”?")),
            text("Only the playlist goes; its songs stay in your library.").size(13.5).color(theme::subtext()),
            buttons(action("Delete", theme::danger, Some(Message::PlaylistSubmit))),
        ],
        PlaylistDialog::Add { songs } => {
            let mut list = column![].spacing(2);
            for name in persist::playlist_names() {
                let n = persist::get(|db| db.playlists.get(&name).map_or(0, Vec::len));
                let line = row![icons::icon(icons::QUEUE_MUSIC, 20.0).color(theme::accent()), one_line(name.clone(), 14.0).weight(Weight::Medium).width(Fill), quiet(n.to_string(), 12.5)].spacing(14).align_y(Center);
                list = list.push(button(line).padding([10, 12]).width(Fill).style(theme::row(false)).on_press(Message::AddTo(name)));
            }
            let new = button(row![icons::icon(icons::ADD, 20.0), text("New playlist").size(14)].spacing(14).align_y(Center)).padding([10, 12]).width(Fill).style(theme::row(false)).on_press(Message::AskNew(songs.clone()));
            let what = match &songs[..] {
                [one] => app.song(one).map(|s| s.title.clone()).unwrap_or_default(),
                more => count(more.len(), "song", "songs"),
            };
            column![title("Add to playlist"), quiet(what, 13.0), new, scrollable(list).direction(thin()).style(theme::scrollbar)]
        }
    }
    .spacing(14)
    .into()
}

// ── Deleting ──────────────────────────────────────────────────────────────────

fn delete<'a>(app: &'a App, paths: &'a [std::path::PathBuf]) -> El<'a> {
    let what = match paths {
        [one] => format!("Delete “{}”?", app.song(one).map(|s| s.title.as_str()).unwrap_or("this song")),
        more => format!("Delete {} songs?", more.len()),
    };
    let note = "The file goes to a backup for 3 days, then it is gone for good. If you add the song again before that, it comes back from the backup.";
    column![title(what), text(note).size(13.5).color(theme::subtext()), buttons(action("Delete", theme::danger, Some(Message::Delete)))].spacing(16).into()
}

/// An album or genre. Its songs stay, unless asked for.
fn delete_group<'a>(app: &'a App, page: &'a Page) -> El<'a> {
    let Some((kind, name)) = page.album_or_genre() else { return space().into() };
    let what = if kind == Kind::Album { "album" } else { "genre" };
    let songs = app.songs_of(page);
    let one = songs.len() == 1;
    let stay = if one { "Its song stays".to_string() } else { format!("Its {} songs stay", songs.len()) };
    let note = format!("{stay} in your library, without {} {what}. You can bring it back in the settings, under Library.", if kind == Kind::Album { "an" } else { "a" });
    let mut list = column(songs.iter().take(5).map(|s| one_line(s.title.clone(), 13.5).width(Fill).into())).spacing(5);
    if songs.len() > 5 {
        list = list.push(quiet(format!("and {} more", songs.len() - 5), 13.0));
    }
    let mut end = row![space().width(Fill), action("Cancel", theme::secondary, Some(Message::CloseDialog)), action("Delete", theme::danger, Some(Message::DeleteGroup(false)))].spacing(10);
    if kind == Kind::Album {
        let too = button(text(if one { "Delete its song too" } else { "Delete its songs too" }).size(13.5).color(theme::red())).padding([9, 12]).style(theme::ghost);
        end = row![super::hint(too.on_press(Message::DeleteGroup(true)), "They are kept in a backup for 3 days"), end];
    }
    let list = container(list).padding([10, 14]).width(Fill).style(theme::fill(theme::tint(0.06), theme::small_radius()));
    column![title(format!("Delete the {what} “{name}”?")), text(note).size(13.5).color(theme::subtext()), list, end.align_y(Center)].spacing(16).into()
}

fn forget<'a>() -> El<'a> {
    let note = "Which songs you heard, when and for how long is deleted from this computer for good. Your songs, playlists and likes stay.";
    column![title("Forget what you listened to?"), text(note).size(13.5).color(theme::subtext()), buttons(action("Forget it all", theme::danger, Some(Message::ForgetHistory)))].spacing(16).into()
}

// ── Details ───────────────────────────────────────────────────────────────────

fn tags(d: &TagEditor) -> El<'_> {
    let many = d.songs.len() > 1;
    let mut fields = column![].spacing(8);
    for (tag, label) in TAGS {
        let on = d.changed.contains(&tag);
        let value = &d.values[&tag];
        let hint = if tag == Tag::Cover { "Path to an image" } else if many && value.is_empty() { "Different values" } else { "" };
        let input = field(hint, value).on_input(move |v| Message::TagValue(tag, v)).on_submit(Message::TagSave).padding([8, 12]);
        let input = if tag == Tag::Title { input.id(DIALOG_ID) } else { input };
        let mut line = row![checkbox(on).on_toggle(move |v| Message::TagOn(tag, v)).size(17).style(theme::checkbox), text(label).size(13).width(96).color(theme::subtext()), input].spacing(10).align_y(Center);
        if tag == Tag::Cover {
            line = line.push(icon_button(icons::FOLDER_OPEN, 18.0, "Choose a picture", Some(Message::TagPickCover)));
            line = line.push(icon_button(icons::SEARCH, 18.0, "Find a cover online", Some(Message::TagSearchCover)));
        }
        fields = fields.push(line);
    }
    let whole = checkbox(d.whole_album).label("Every song of the same album").on_toggle(Message::TagAlbum).size(17).text_size(13).style(theme::checkbox);
    let head = if many { format!("Edit {} songs", d.songs.len()) } else { "Edit details".into() };
    column![
        title(head),
        quiet("Only what is ticked changes.", 13.0),
        scrollable(fields.padding(iced::Padding::ZERO.right(10))).direction(thin()).style(theme::scrollbar),
        whole,
        buttons(action("Save", theme::primary, (!d.changed.is_empty()).then_some(Message::TagSave))),
    ]
    .spacing(14)
    .into()
}

// ── YouTube ───────────────────────────────────────────────────────────────────

fn youtube<'a>(app: &'a App, d: &'a YtSearch) -> El<'a> {
    let search = field("Search YouTube, or paste a link to a song, album or playlist", &d.query).id(DIALOG_ID).on_input(Message::YtQuery).on_submit(Message::YtSubmit);
    let go = action(if d.searching { "Searching…" } else { "Search" }, theme::primary, (!d.searching && !d.query.trim().is_empty()).then_some(Message::YtSubmit));

    let line = |i: usize| -> El<'a> {
        let r = &d.results[i];
        let thumb: El<'a> = match d.thumbs.get(&r.id) {
            Some(h) => image(h.clone()).width(96).height(54).content_fit(ContentFit::Cover).border_radius(6.0).into(),
            None => container(icons::filled(icons::SMART_DISPLAY, 22.0).color(theme::overlay0())).center_x(96).center_y(54).style(theme::fill(theme::tint(0.07), 6.0)).into(),
        };
        let have = d.saved.contains(&i) || app.library.iter().any(|s| s.track.yt_id.as_deref() == Some(&r.id));
        let get: El<'a> = if d.downloading == Some(i) {
            container(quiet("Adding…", 12.5)).padding([0, 8]).into()
        } else if have {
            super::hint(container(icons::filled(icons::CHECK_CIRCLE, 20.0).color(theme::green())).padding(8), "In your library")
        } else {
            icon_button(icons::DOWNLOAD, 20.0, "Add to your library", d.downloading.is_none().then_some(Message::YtDownload(i)))
        };
        let names = column![one_line(r.title.clone(), 14.0).weight(Weight::Medium).width(Fill), quiet(r.uploader.clone(), 12.5)].width(Fill);
        let body = row![thumb, names, quiet(r.duration.clone(), 12.5), get].spacing(12).align_y(Center);
        let row = button(body).padding([6, 8]).width(Fill).style(theme::row(d.selected == Some(i))).on_press(Message::YtSelect(i));
        mouse_area(row).on_double_click(Message::YtDownload(i)).into()
    };

    let mut note: Option<Element<'a, Message>> = None;
    if let Some(e) = &d.error {
        note = Some(row![icons::icon(icons::ERROR, 18.0).color(theme::red()), text(e.as_str()).size(13).color(theme::red()).width(Fill)].spacing(8).align_y(Center).into());
    } else if let Some(s) = &d.status {
        note = Some(quiet(s.clone(), 13.0).into());
    }

    let results: El<'a> = if d.results.is_empty() {
        let say = if d.searching { "Searching…" } else { "Songs you add are saved in your music folder and work offline." };
        container(column![icons::icon(icons::SMART_DISPLAY, 44.0).color(theme::overlay0()), quiet(say, 13.5)].spacing(10).align_x(Center)).center(Fill).into()
    } else {
        scrollable(column((0..d.results.len()).map(line)).spacing(2).padding(iced::Padding::ZERO.right(10))).height(Fill).direction(thin()).style(theme::scrollbar).into()
    };
    let body: El<'a> = match d.selected.and_then(|i| d.results.get(i).map(|r| (i, r))).filter(|_| app.window.width > 860.0) {
        Some((i, r)) => {
            let large: El<'a> = match d.preview.as_ref().filter(|(id, _)| *id == r.id) {
                Some((_, h)) => image(h.clone()).width(300).height(169).content_fit(ContentFit::Cover).border_radius(theme::small_radius()).into(),
                None => match d.thumbs.get(&r.id) {
                    Some(h) => image(h.clone()).width(300).height(169).content_fit(ContentFit::Cover).border_radius(theme::small_radius()).into(),
                    None => placeholder(icons::SMART_DISPLAY, 169.0, theme::small_radius()),
                },
            };
            let details = column![
                large,
                text(r.title.as_str()).size(15).font(icons::font_for(&r.title, Weight::Semibold)),
                quiet(format!("{} · {}", r.uploader, r.duration), 13.0),
                action("Add to library", theme::primary, (d.downloading.is_none() && !d.saved.contains(&i)).then_some(Message::YtDownload(i))),
            ];
            row![container(results).width(Fill), details.spacing(10).width(300)].spacing(18).into()
        }
        None => results,
    };

    if let Some(tools) = super::tools(app) {
        return column![title("Add music"), tools].spacing(14).into();
    }
    let mut c = column![title("Add music"), row![search, go].spacing(10).align_y(Center)].spacing(14);
    if let Some(list) = &d.list_title {
        let all = action("Add all as a playlist", theme::secondary, Some(Message::YtDownloadAll));
        c = c.push(row![one_line(format!("{list} · {}", count(d.results.len(), "song", "songs")), 14.0).weight(Weight::Semibold).width(Fill), all].align_y(Center));
    }
    if let Some(n) = note {
        c = c.push(n);
    }
    c.push(container(body).height((app.window.height - 250.0).clamp(180.0, 480.0))).into()
}

// ── Lyrics ────────────────────────────────────────────────────────────────────

fn lyrics<'a>(app: &'a App, d: &'a OtherLyrics) -> El<'a> {
    let search = field("Title and artist", &d.query).id(DIALOG_ID).on_input(Message::LyricsQuery).on_submit(Message::LyricsSearch);
    let looking = d.found.is_none();
    let go = action(if looking { "Looking…" } else { "Search" }, theme::primary, (!looking && !d.query.trim().is_empty()).then_some(Message::LyricsSearch));
    let secs = d.song.track.duration.as_secs_f64();

    let line = |i: usize, o: &'a crate::lyrics::Offer| -> El<'a> {
        let start = column(o.start.iter().map(|l| one_line(l.as_str(), 14.0).weight(Weight::Medium).width(Fill).into())).width(Fill);
        let by = [o.title.as_str(), o.artist.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let kind = match () {
            _ if o.fits(secs) => one_line("In time with the song", 12.5).color(theme::green()),
            _ if o.synced => one_line("Timed for another length", 12.5).color(theme::subtext()),
            _ => one_line("Only the words", 12.5).color(theme::subtext()),
        };
        let length = if o.secs > 0.0 { format!("{}:{:02}", o.secs as u32 / 60, o.secs as u32 % 60) } else { String::new() };
        let about = [o.lang.map(crate::lang::name).unwrap_or_default().to_string(), length].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let side = column![kind, quiet(about, 12.5)].align_x(iced::Right).spacing(2);
        let body = row![column![start, quiet(by, 12.5)].spacing(2).width(Fill), side].spacing(14).align_y(Center);
        button(body).padding([8, 12]).width(Fill).style(theme::row(false)).on_press(Message::LyricsChoose(i)).into()
    };
    let say = |glyph, what: String| -> El<'a> { container(column![icons::icon(glyph, 40.0).color(theme::overlay0()), text(what).size(13.5).color(theme::subtext()).center()].spacing(10).align_x(Center)).center(Fill).into() };
    let body = match &d.found {
        None => say(icons::LYRICS, "Looking…".into()),
        Some(Err(e)) => say(icons::ERROR, e.clone()),
        Some(Ok(offers)) if offers.is_empty() => say(icons::LYRICS, "Nothing here for these words. Try the title alone, or the name it has in its own language. You can also copy the lyrics from anywhere and paste them.".into()),
        Some(Ok(offers)) => scrollable(column(offers.iter().enumerate().map(|(i, o)| line(i, o))).spacing(2).padding(iced::Padding::ZERO.right(10))).height(Fill).direction(thin()).style(theme::scrollbar).into(),
    };
    let others = row![
        action("Paste from the clipboard", theme::secondary, Some(Message::LyricsPaste)),
        action("Choose automatically again", theme::secondary, Some(Message::LyricsReload)),
        space().width(Fill),
    ];
    column![
        title(format!("Lyrics for “{}”", d.song.title)),
        row![search, go].spacing(10).align_y(Center),
        container(body).height((app.window.height - 290.0).clamp(150.0, 460.0)),
        others.spacing(10),
    ]
    .spacing(14)
    .into()
}

// ── Your listening ────────────────────────────────────────────────────────────

fn share<'a>(app: &App, what: &Shown, picture: Option<&image::Handle>) -> El<'a> {
    let lines: Option<El<'a>> = match what {
        Shown::Words(path, first, n) => {
            let (path, first, n) = (path.clone(), *first, *n);
            let to = |more: bool| Message::Share(Shown::Words(path.clone(), first, if more { n + 1 } else { n - 1 }));
            let step = |glyph, says, on: bool, more| icon_button(glyph, 18.0, says, on.then(|| to(more)));
            let said = quiet(crate::app::count(n, "line", "lines"), 13.0);
            Some(container(row![step(icons::REMOVE, "One line less", n > 1, false), said, step(icons::ADD, "One line more", n < MOST_LINES, true)].spacing(8).align_y(Center)).center_x(Fill).into())
        }
        Shown::Listening => None,
    };
    let height = (app.window.height - if lines.is_some() { 240.0 } else { 190.0 }).clamp(150.0, 500.0);
    let shown: El<'a> = match picture {
        Some(h) => image(h.clone()).width(height * 0.8).height(height).border_radius(theme::small_radius()).into(),
        None => container(quiet("Drawing…", 13.5)).center(height).into(),
    };
    column![title("Share as a picture"), container(shown).center_x(Fill)].push(lines).push(buttons(action("Save…", theme::primary, picture.map(|_| Message::SaveShared)))).spacing(16).into()
}

// ── Shortcuts ─────────────────────────────────────────────────────────────────

fn shortcuts<'a>(app: &App, editor: &KeyEditor) -> El<'a> {
    let line = |(id, _, what): (&'static str, &[&str], &'static str)| -> El<'a> {
        let waits = editor.waiting == Some(id);
        let key = keys::key_of(&app.cfg.shortcuts, id);
        let own = app.cfg.shortcuts.contains_key(id);
        let label = if waits { "Press a key…".into() } else { keys::shown(key) };
        let color = if own { theme::accent() } else if key.is_empty() { theme::overlay0() } else { theme::text() };
        let label = text(label).size(12).font(icons::ui(Weight::Medium));
        let key = button(if waits { label } else { label.color(color) }).padding([3, 9]).style(theme::chip(waits)).on_press(Message::WaitForKey(id));
        row![container(key).width(118), text(what).size(13).width(Fill)].align_y(Center).into()
    };
    let half = |all: &[(&'static str, &[&str], &'static str)]| column(all.iter().map(|a| line(*a))).spacing(6).width(Length::Fill);
    let (left, right) = keys::ACTIONS.split_at(keys::ACTIONS.len().div_ceil(2));
    let note = if editor.note.is_empty() || app.cfg.shortcuts.is_empty() { "Click a key to choose another one.".to_string() } else { editor.note.clone() };
    let foot = row![quiet(note, 13.0).width(Fill), action("Back to the usual keys", theme::secondary, (!app.cfg.shortcuts.is_empty()).then_some(Message::Set(Set::Revert(&[Part::Keys]))))].align_y(Center);
    column![title("Keyboard shortcuts"), scrollable(row![half(left), half(right)].spacing(20)).direction(thin()).style(theme::scrollbar).height(Length::Shrink), foot].spacing(16).into()
}

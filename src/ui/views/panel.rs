//! The panel beside the page: the lyrics, or what plays next.

use iced::font::Weight;
use iced::widget::{button, column, container, hover, mouse_area, row, scrollable, space};
use iced::{Alignment, Center, Fill};

use super::songs::thin;
use super::{chip, cover, heading, hint, icon_button, labelled, one_line, quiet, text, El};
use crate::app::{App, Menu, Message, Panel, Set, SongRef};
use crate::lang;
use crate::lyrics::{self, Lyrics, Want};
use crate::ui::widgets::lyrics::LyricsView;
use crate::ui::{icons, theme};

/// `large`: on the Now Playing page.
pub fn view(app: &App, which: Panel, large: bool) -> El<'_> {
    let tab = |label: &'static str, p: Panel| chip(label, which == p, if which == p { Message::Loaded } else { Message::ShowPanel(p) });
    let head = row![tab("Lyrics", Panel::Lyrics), tab("Up next", Panel::Queue), space().width(Fill)].spacing(8).align_y(Center);
    let head = if large { head } else { head.push(icon_button(icons::CLOSE, 18.0, "Close", Some(Message::ShowPanel(which)))) };
    let body = match which {
        Panel::Lyrics => lyrics(app, large),
        Panel::Queue => queue(app),
    };
    column![container(head).padding(iced::Padding::from([10, 14])), body].into()
}

// ── Lyrics ────────────────────────────────────────────────────────────────────

fn message<'a>(glyph: char, title: &'a str, more: String, button: Option<El<'a>>) -> El<'a> {
    let mut c = column![icons::icon(glyph, 40.0).color(theme::overlay0()), heading(title, 16.0), text(more).size(13).color(theme::subtext()).center()].spacing(8).align_x(Center);
    if let Some(b) = button {
        c = c.push(space().height(6)).push(b);
    }
    container(c).center(Fill).padding(24).into()
}

fn lyrics(app: &App, large: bool) -> El<'_> {
    let Some(song) = &app.current else {
        return message(icons::LYRICS, "Lyrics", "Play a song to see its lyrics here.".into(), None);
    };
    let path = song.path();
    let Some(sheet) = app.book.sheet(path) else {
        return message(icons::LYRICS, "Looking for the lyrics…", String::new(), None);
    };
    let again = || Some(labelled(icons::REFRESH, "Look again", theme::secondary, Message::LyricsReload));
    let lines = match &sheet.lyrics {
        Lyrics::Synced(l) | Lyrics::Plain(l) => l,
        Lyrics::Instrumental => return message(icons::MUSIC_NOTE, "Instrumental", "This song has no words.".into(), None),
        Lyrics::Error(e) => return message(icons::ERROR, "Couldn't load the lyrics", e.clone(), again()),
        Lyrics::NotFound => {
            let more = if app.cfg.lyrics_online { "Nobody has shared lyrics for this song yet." } else { "Looking online is switched off in the settings." };
            return message(icons::LYRICS, "No lyrics found", more.into(), again());
        }
    };
    // On the Now Playing page there is room for larger text.
    let size = app.cfg.lyrics_size * if large { 1.2 } else { 1.0 };
    let view = LyricsView::new(lines, sheet.lyrics.is_synced(), app.clock.clone(), app.lyrics_offset, sheet.lang)
        .look(size, app.lyrics_color(), app.cfg.lyrics_align == "center")
        .readings(app.book.readings(path))
        .below(app.book.pronunciation(path), app.book.translation(path));

    let switch = |label: String, want: Want, says: &'static str| {
        let on = want.is_on(&app.cfg);
        hint(button(one_line(label, 12.5).weight(Weight::Medium)).padding([5, 12]).style(theme::chip(on)).on_press(Message::Set(Set::Extra(want, !on))), says)
    };
    let mut tools = row![].spacing(6).align_y(Center);
    let offers = |want| lyrics::offers(sheet.lang, want);
    if offers(Want::Translation) {
        tools = tools.push(switch("Translation".into(), Want::Translation, "The meaning under each line, by Google Translate (G)"));
    }
    if offers(Want::Pronunciation) {
        let name = lang::pronunciation_name(sheet.lang);
        tools = tools.push(switch(name.into(), Want::Pronunciation, "How each line is said, under it (J)"));
    }
    for (want, name) in [(Want::Furigana, "Furigana"), (Want::PinyinAbove, "Pinyin above")] {
        if offers(want) {
            tools = tools.push(switch(name.into(), want, "The reading over each character"));
        }
    }
    let mut about = match (sheet.lang, sheet.lyrics.is_synced()) {
        (Some(l), true) => lang::name(l).to_string(),
        (Some(l), false) => format!("{} · not timed to the music", lang::name(l)),
        (None, true) => String::new(),
        (None, false) => "Not timed to the music".into(),
    };
    if let Some(note) = app.book.note(path) {
        about = note;
    }
    let mut foot = row![quiet(about, 12.0).width(Fill)].spacing(6).align_y(Center);
    if app.lyrics_offset != 0.0 {
        let label = format!("{:+.1} s", app.lyrics_offset);
        let b = button(row![one_line(label, 12.0), icons::icon(icons::CLOSE, 13.0)].spacing(4).align_y(Center)).padding([3, 9]).style(theme::chip(false)).on_press(Message::LyricsReset);
        foot = foot.push(hint(b, "The lyrics are shifted by this much ([ and ] change it). Click to undo."));
    }
    let foot = column![scrollable(tools).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::hidden())), foot].spacing(8);
    column![container(view).height(Fill), container(foot).padding(iced::Padding::from([10, 16]))].into()
}

// ── Up next ───────────────────────────────────────────────────────────────────

fn queue(app: &App) -> El<'_> {
    if app.queue.is_empty() {
        return message(icons::QUEUE_MUSIC, "Nothing up next", "Play an album, a playlist or your whole library.".into(), None);
    }
    let line = |i: usize, song: &SongRef| -> El<'_> {
        let here = i == app.pos;
        let names = column![
            one_line(song.title.clone(), 13.5).weight(Weight::Medium).color(if here { theme::accent() } else { theme::text() }),
            quiet(song.artist.clone(), 12.0),
        ]
        .width(Fill);
        let body = row![cover(app, song.path(), 40.0, theme::small_radius().min(8.0)), names, quiet(song.track.duration_str(), 12.0)].spacing(12).align_y(Center).height(Fill);
        let body = button(body).padding([0, 8]).height(52).width(Fill).style(theme::row(here)).on_press(Message::QueueJump(i));
        let path = song.path().to_path_buf();
        let row: El<'_> = if here {
            body.into()
        } else {
            let remove = button(icons::icon(icons::CLOSE, 16.0)).padding(6).style(|t, s| button::Style { background: Some(theme::surface0().into()), ..theme::ghost(t, s) }).on_press(Message::QueueRemove(i));
            hover(body, container(remove).width(Fill).height(52).padding([0, 8]).align_x(Alignment::End).align_y(Center))
        };
        mouse_area(row).on_right_press(Message::OpenMenu(Menu::Songs(vec![path]))).into()
    };
    let title = |s: &'static str| container(one_line(s, 12.5).weight(Weight::Semibold).color(theme::subtext())).padding([6, 8]);
    let mut list = column![].spacing(2).padding([0, 8]).width(Fill);
    if let Some(now) = app.queue.get(app.pos) {
        list = list.push(title("Now playing")).push(line(app.pos, now));
    }
    let left = app.queue.len().saturating_sub(app.pos + 1);
    if left > 0 {
        list = list.push(row![title("Next").width(Fill), button(quiet("Clear", 12.5)).padding([4, 10]).style(theme::ghost).on_press(Message::QueueClear)].align_y(Center));
    }
    // Long queues: as many as anyone looks through.
    const SHOWN: usize = 100;
    for (i, song) in app.queue.iter().enumerate().skip(app.pos + 1).take(SHOWN) {
        list = list.push(line(i, song));
    }
    if left > SHOWN {
        list = list.push(container(quiet(format!("and {} more", left - SHOWN), 12.5)).padding(10));
    }
    scrollable(list.push(space().height(12))).height(Fill).direction(thin()).style(theme::scrollbar).into()
}


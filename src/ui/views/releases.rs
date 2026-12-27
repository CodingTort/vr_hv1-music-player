//! What artists brought out: all of it, one release, and the new ones on the
//! Home page.

use iced::widget::{column, container, mouse_area, row, scrollable, space};
use iced::{mouse, Center, Fill};

use super::home::{card, Cards};
use super::songs::{banner, guest_row, thin};
use super::{chip, group_cover, heading, labelled, quiet, text, El};
use crate::app::{count, App, Group, Message, Page, LIST_ID};
use crate::pictures::Picture;
use crate::releases::Release;
use crate::ui::{icons, theme};

fn picture<'a>(app: &'a App, r: &Release, size: f32) -> El<'a> {
    let picture = Picture::Album(r.art.clone());
    group_cover(app, &Group { name: String::new(), count: 0, cover: picture.file(), picture: Some(picture), artist: String::new() }, size, theme::small_radius())
}

fn release_card<'a>(app: &'a App, r: &Release, below: String, size: f32) -> El<'a> {
    let r = Box::new(r.clone());
    let picture = picture(app, &r, size);
    card(picture, r.name.clone(), below, size, Message::Go(Page::Release(r.clone())), Message::PlayRelease(r), None, false)
}

pub fn new_card<'a>(app: &'a App, r: &Release, size: f32) -> El<'a> {
    release_card(app, r, format!("{} · {}", r.artist, r.when()), size)
}

/// Everything an artist brought out, newest first.
pub fn all<'a>(app: &'a App, artist: &'a str) -> El<'a> {
    let all = &app.releases;
    let shown: Vec<_> = all.all.iter().filter(|(r, _)| all.albums.is_none_or(|albums| albums == (r.kind == "Album"))).collect();
    let kinds = [("All", None), ("Albums", Some(true)), ("Singles and EPs", Some(false))];
    let kinds = row(kinds.map(|(name, kind)| chip(name, all.albums == kind, Message::ReleaseKind(kind)))).spacing(8);
    let head = row![heading(format!("{artist}: all releases"), 28.0).width(Fill), kinds].spacing(12).align_y(Center);
    let say = match &all.error {
        _ if all.asking => Some(("Looking for them…", "")),
        Some(e) => Some(("Couldn't ask the music catalogue", e.as_str())),
        None if shown.is_empty() => Some(("Nothing found", "Apple's music catalogue has none of theirs.")),
        None => None,
    };
    if let Some((say, more)) = say {
        let empty = column![icons::icon(icons::ALBUM, 44.0).color(theme::overlay0()), heading(say, 17.0), text(more).size(13.5).color(theme::subtext())].spacing(8).align_x(Center);
        return column![head, container(empty).center_x(Fill).padding([60, 24])].padding(24).into();
    }
    let cards = Cards::of(app);
    let size = cards.size();
    cards.page(app, head.into(), shown.len(), |i| {
        let (r, own) = shown[i];
        release_card(app, r, format!("{}{} · {}", if *own { "✓ " } else { "" }, r.kind, r.when()), size)
    })
}

/// One release and its songs.
pub fn one<'a>(app: &'a App, r: &'a Release) -> El<'a> {
    let open = &app.opened;
    let small = app.page_width() < 560.0;
    let artist = mouse_area(quiet(r.artist.clone(), 13.5).color(theme::text())).interaction(mouse::Interaction::Pointer).on_press(Message::Go(Page::Artist(r.artist.clone())));
    let about = row![artist, quiet(format!(" · {} · {}", r.full_date(), count(r.songs as usize, "song", "songs")), 13.5)];
    let buttons: El<'a> = if open.songs.is_empty() {
        space().height(36).into()
    } else {
        labelled(icons::PLAY_ARROW, "Play", theme::primary, Message::PlayRelease(Box::new(r.clone())))
    };
    let kind: El<'a> = if small { space().into() } else { quiet(r.kind.clone(), 12.5).into() };
    let names = column![kind, heading(r.name.clone(), if small { 22.0 } else { 34.0 }).width(Fill), about, space().height(8), buttons].spacing(2).width(Fill);
    let on_youtube = || labelled(icons::SEARCH, "Look for it on YouTube", theme::secondary, Message::MoreFrom(format!("{} {}", r.artist, r.name)));
    let say = |s: String| quiet(s, 14.0);
    let songs: El<'a> = if !r.is_out() {
        say(format!("It comes out on {}.", r.full_date())).into()
    } else if let Some(tools) = super::tools(app) {
        tools
    } else if open.asking {
        say("Looking for its songs…".into()).into()
    } else if let Some(e) = &open.error {
        text(e.as_str()).size(14).color(theme::red()).into()
    } else if open.songs.is_empty() {
        column![say("YouTube Music doesn't seem to have it.".into()), on_youtube()].spacing(12).into()
    } else {
        column(open.songs.iter().map(|s| guest_row(app, s))).into()
    };
    let listed = !open.songs.is_empty();
    let page = column![banner(app, picture(app, r, if small { 102.0 } else { 160.0 }), names.into()), container(songs).padding(if listed { [8, 8] } else { [16, 24] })];
    scrollable(page).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar).into()
}

//! "Your listening": how much, what and when, from the history that is kept
//! on this computer.

use std::time::Duration;

use iced::font::Weight;
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, hover, mouse_area, row, scrollable, space, tooltip};
use iced::{Alignment, Center, Fill};

use super::songs::thin;
use super::{chip, cover, heading, labelled, one_line, placeholder, quiet, text, El};
use crate::app::{count, App, Menu, Message, Page, Shown, LIST_ID};
use crate::history::{Figures, Period, Top};
use crate::ui::{icons, theme};

const GAP: f32 = 14.0;

pub fn view(app: &App) -> El<'_> {
    let (period, f) = (app.figures.0, &app.figures.1);
    let periods = row(Period::ALL.map(|(p, name)| chip(name, p == period, Message::Listening(p)))).spacing(8).wrap();
    let wide = app.page_width() > 780.0;
    let share: El<'_> = if f.plays == 0 { space().into() } else { labelled(icons::IMAGE, "Share as a picture", theme::secondary, Message::Share(Shown::Listening)) };
    let mut page = column![row![heading("Your listening", 28.0).width(Fill), share].height(38).align_y(Center), periods].spacing(GAP).padding(24).width(Fill);
    if f.plays == 0 {
        let empty = column![
            icons::icon(icons::INSIGHTS, 44.0).color(theme::overlay0()),
            heading(if crate::history::is_empty() { "Nothing here yet" } else { "No music in this time" }, 17.0),
            text("A song counts once you have heard half a minute of it.").size(13.5).color(theme::subtext()),
        ];
        page = page.push(container(empty.spacing(8).align_x(Center)).center_x(Fill).padding([60, 24]));
    } else {
        let pair = |a: El<'static>, b: El<'static>| -> El<'static> { if wide { row![a, b].spacing(GAP).into() } else { column![a, b].spacing(GAP).into() } };
        let tiles = tiles(period, f);
        page = page.push(if wide {
            row(tiles).spacing(GAP).into()
        } else {
            let mut tiles = tiles.into_iter();
            let mut two = || row(tiles.by_ref().take(2)).spacing(GAP);
            El::from(column![two(), two()].spacing(GAP))
        });
        let every = match period {
            Period::Week | Period::Month => "Each day",
            _ => "Each month",
        };
        let hours: Vec<(String, u64)> = f.hours.iter().enumerate().map(|(h, s)| (hour(h), *s)).collect();
        page = page.push(pair(chart(every, &f.over_time, f.over_time.len().div_ceil(8)), chart("Time of day", &hours, 6)));
        let songs = ranked(app, "Songs", &f.songs, Kind::Song);
        let artists = ranked(app, "Artists", &f.artists, Kind::Artist);
        page = page.push(if wide { row![songs, artists].spacing(GAP).into() } else { El::from(column![songs, artists].spacing(GAP)) });
        if !f.albums.is_empty() {
            page = page.push(ranked(app, "Albums", &f.albums, Kind::Album));
        }
    }
    if let Some(since) = crate::history::since() {
        let forget = button(quiet("Forget it all…", 12.5)).padding([4, 10]).style(theme::ghost).on_press(Message::OpenDialog(crate::app::Dialog::ForgetHistory));
        page = page.push(row![quiet(format!("Counted since {since}, on this computer only."), 12.5).width(Fill), forget].align_y(Center));
    }
    scrollable(page).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar).into()
}

fn card<'a>(content: impl Into<El<'a>>) -> container::Container<'a, Message> {
    container(content).padding(18).width(Fill).style(theme::fill(theme::tint(0.045), theme::corner_radius().min(16.0)))
}

/// "1 h 5 min", "42 min", "50 s".
pub fn time(secs: u64) -> String {
    if secs < 60 { format!("{secs} s") } else { super::length_text(Duration::from_secs(secs)) }
}

fn hour(h: usize) -> String {
    format!("{h:02}:00")
}

/// The figures that matter most, with a word about each.
fn tiles(period: Period, f: &Figures) -> Vec<El<'static>> {
    let tile = |label: &'static str, value: String, more: String| -> El<'static> { card(column![quiet(label, 13.0), heading(value, 26.0), quiet(more, 12.5)].spacing(4)).into() };
    let than = if period == Period::Week { "the 7 days before" } else { "the 30 days before" };
    let change = match f.before {
        Some(before) if f.secs >= before => format!("{} more than in {than}", time(f.secs - before)),
        Some(before) => format!("{} less than in {than}", time(before - f.secs)),
        None => format!("{} a song", time(f.secs / f.plays.max(1) as u64)),
    };
    let (now, longest) = f.streak;
    vec![
        tile("Listened", time(f.secs), change),
        tile("Songs played", f.plays.to_string(), format!("{} different ones", f.different.0)),
        tile("Artists", f.different.1.to_string(), if f.new_songs == 0 { "No new songs".into() } else { count(f.new_songs, "song new to you", "songs new to you") }),
        tile("Days in a row", now.to_string(), format!("The longest: {}", count(longest as usize, "day", "days"))),
    ]
}

/// Columns over time, the highest with its value. `step`: every how many get
/// their name below.
fn chart(title: &'static str, all: &[(String, u64)], step: usize) -> El<'static> {
    const HEIGHT: f32 = 120.0;
    let most = all.iter().map(|(_, s)| *s).max().unwrap_or(0).max(1);
    let highest = all.iter().position(|(_, s)| *s == most);
    let columns = row(all.iter().enumerate().map(|(i, (name, secs))| {
        let h = (HEIGHT - 20.0) * *secs as f32 / most as f32;
        let bar = container(space()).width(Fill).max_width(24).height(if *secs > 0 { h.max(2.0) } else { 0.0 }).style(|_| container::Style {
            background: Some(theme::accent().into()),
            border: iced::Border { radius: iced::border::top(4.0), ..Default::default() },
            ..Default::default()
        });
        let value: El<'static> = if Some(i) == highest { container(text(time(*secs)).size(11).color(theme::subtext()).wrapping(iced::widget::text::Wrapping::None)).into() } else { space().into() };
        let column = column![space().height(Fill), value, bar].align_x(Center).width(Fill).height(HEIGHT).padding([0, 1]);
        let lit = container(space()).width(Fill).height(HEIGHT).style(theme::fill(theme::tint(0.08), 3.0));
        let says = container(row![quiet(name.clone(), 12.0), one_line(if *secs > 0 { time(*secs) } else { "nothing".into() }, 12.0).weight(Weight::Semibold)].spacing(8));
        tooltip(hover(column, lit), says.padding([5, 9]).style(theme::hint), Position::Top).gap(4).into()
    }));
    let names = row(all.iter().enumerate().map(|(i, (name, _))| {
        // (Wider than its column, it reaches over the next ones, which have none.)
        let name = if i % step == 0 { name.clone() } else { String::new() };
        container(text(name).size(11).color(theme::subtext()).wrapping(iced::widget::text::Wrapping::None)).width(Fill).align_x(if step == 1 { Alignment::Center } else { Alignment::Start }).into()
    }));
    let base = container(space()).width(Fill).height(1).style(theme::fill(theme::tint(0.16), 0.0));
    card(column![one_line(title, 14.0).weight(Weight::Semibold), space().height(10), columns, base, space().height(5), names]).into()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Song,
    Artist,
    Album,
}

fn ranked<'a>(app: &'a App, title: &'static str, all: &[Top], kind: Kind) -> El<'a> {
    let most = all.first().map_or(1, |t| t.plays).max(1);
    let line = |(i, t): (usize, &Top)| -> El<'a> {
        let there = app.song(&t.path).is_some();
        let picture = if there { cover(app, &t.path, 40.0, if kind == Kind::Artist { 20.0 } else { theme::small_radius().min(8.0) }) } else { placeholder(icons::MUSIC_NOTE, 40.0, 8.0) };
        let mut names = column![one_line(t.name.clone(), 13.5).weight(Weight::Medium)].spacing(3).width(Fill);
        names = names.push(quiet(if kind == Kind::Artist { time(t.secs) } else { format!("{} · {}", t.by, time(t.secs)) }, 12.0));
        // As long as it was played often, thin under the names.
        let share = (t.plays as f32 / most as f32 * 1000.0) as u16;
        let bar = row![
            container(space()).width(iced::Length::FillPortion(share.max(1))).height(3).style(theme::fill(theme::accent(), 1.5)),
            space().width(iced::Length::FillPortion((1000 - share).max(1)))
        ];
        let number = container(quiet((i + 1).to_string(), 13.0)).width(20).align_x(Alignment::End);
        let line = row![number, picture, names.push(bar), container(one_line(t.plays.to_string(), 14.0).weight(Weight::Semibold)).align_x(Alignment::End)].spacing(12).align_y(Center);
        let (open, menu) = match kind {
            Kind::Song => (Message::PlayFrom(Page::Songs, Some(t.path.clone())), Menu::Songs(vec![t.path.clone()])),
            Kind::Artist => (Message::Go(Page::Artist(t.name.clone())), Menu::Group(Page::Artist(t.name.clone()))),
            Kind::Album => (Message::Go(Page::Album(t.name.clone())), Menu::Group(Page::Album(t.name.clone()))),
        };
        // What is gone from the library can't be opened.
        let line = button(line).padding([6, 8]).width(Fill).style(theme::row(false)).on_press_maybe(there.then_some(open));
        if there { mouse_area(line).on_right_press(Message::OpenMenu(menu)).into() } else { line.into() }
    };
    let head = row![one_line(title, 14.0).weight(Weight::Semibold).width(Fill), quiet("times played", 12.0)].padding([0, 8]);
    card(column![head, space().height(6)].extend(all.iter().take(if kind == Kind::Album { 5 } else { 10 }).enumerate().map(line)).spacing(2)).padding([18, 10]).into()
}

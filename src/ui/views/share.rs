//! Pictures to show others: "Your listening", or a few lines of a song.
//! They are drawn like the window, but into memory, and twice as large.

use iced::font::Weight;
use iced::widget::image::Handle;
use iced::widget::{column, container, image, row, space, stack};
use iced::{Alignment, Center, ContentFit, Fill, Size};
use iced_runtime::user_interface::{Cache, UserInterface};

use super::listening::time;
use super::{heading, one_line, placeholder, quiet, text, El};
use crate::app::{count, CoverTone};
use crate::history::{Figures, Period, Top};
use crate::ui::{icons, theme};

const SIZE: Size = Size::new(540.0, 675.0);
const SCALE: f32 = 2.0;
/// How many songs and artists there are on it.
pub const MOST: usize = 5;

/// What is on it, with the covers of the songs and the pictures of the
/// artists.
#[derive(Debug, Clone)]
pub struct Share {
    pub period: Period,
    pub figures: Figures,
    /// The cover of the song heard most, blurred.
    pub cover: Option<(Handle, CoverTone)>,
    pub songs: Vec<Option<Handle>>,
    pub artists: Vec<Option<Handle>>,
}

pub fn title(period: Period) -> String {
    match period {
        Period::Week => "My week in music".into(),
        Period::Month => "My month in music".into(),
        Period::Year => chrono::Local::now().format("My %Y in music").to_string(),
        Period::All => "My music so far".into(),
    }
}

/// Lines of a song.
#[derive(Debug, Clone)]
pub struct Words {
    pub title: String,
    pub artist: String,
    pub cover: Option<Handle>,
    pub backdrop: Option<(Handle, CoverTone)>,
    /// Each with how it is said and what it means, if that is shown.
    pub lines: Vec<(String, Vec<String>)>,
}

/// As many as fit.
pub const MOST_LINES: usize = 6;

/// The picture's pixels, and how many there are across and down.
pub fn draw(card: El<'static>) -> Option<(Vec<u8>, u32, u32)> {
    use iced::advanced::renderer::{Headless, Style};
    let renderer = <iced::Renderer as Headless>::new(icons::ui(Weight::Normal), 14.0.into(), None);
    let mut renderer = tokio::runtime::Handle::current().block_on(renderer)?;
    let mut ui: UserInterface<'_, crate::app::Message, iced::Theme, iced::Renderer> = UserInterface::build(card, SIZE, Cache::default(), &mut renderer);
    ui.draw(&mut renderer, &iced::Theme::Dark, &Style { text_color: theme::text() }, iced::mouse::Cursor::Unavailable);
    let size = Size::new((SIZE.width * SCALE) as u32, (SIZE.height * SCALE) as u32);
    let pixels = renderer.screenshot(size, SCALE, theme::base());
    Some((pixels, size.width, size.height))
}

/// A cover behind it all, and the player's name below.
fn on_cover(cover: &Option<(Handle, CoverTone)>, content: iced::widget::Column<'static, crate::app::Message>) -> El<'static> {
    let behind: El<'static> = match cover {
        Some((cover, tone)) => stack![
            image(cover.clone()).width(Fill).height(Fill).content_fit(ContentFit::Cover),
            container(space()).width(Fill).height(Fill).style(theme::fill(theme::with_alpha(theme::base(), tone.veil()), 0.0))
        ]
        .into(),
        None => container(space()).width(Fill).height(Fill).style(theme::gradient(theme::lerp_color(theme::base(), theme::accent(), 0.25), theme::base(), 160.0)).into(),
    };
    // (Pictures that still have to be unpacked would come too late.)
    let tux: El<'static> = match ::image::load_from_memory(crate::app::TUX_PNG) {
        Ok(px) => {
            let px = px.thumbnail(44, 44).to_rgba8();
            image(Handle::from_rgba(px.width(), px.height(), px.into_raw())).height(22).into()
        }
        Err(_) => space().into(),
    };
    let content = content.push(space().height(Fill)).push(row![tux, quiet("vr_hv1's Music Player", 12.5)].spacing(8).align_y(Center));
    stack![behind, container(content).padding(28).width(Fill).height(Fill)].width(Fill).height(Fill).into()
}

pub fn words(w: &Words) -> El<'static> {
    let picture: El<'static> = match &w.cover {
        Some(h) => image(h.clone()).width(64).height(64).content_fit(ContentFit::Cover).border_radius(9.0).into(),
        None => placeholder(icons::MUSIC_NOTE, 64.0, 9.0),
    };
    let names = column![one_line(w.title.clone(), 18.0).weight(Weight::Bold).width(Fill), quiet(w.artist.clone(), 14.5)].spacing(2).width(Fill);
    let size = match w.lines.len() {
        ..=2 => 36.0,
        3 | 4 => 29.0,
        _ => 25.0,
    };
    let lines = w.lines.iter().map(|(line, more)| {
        let line = text(line.clone()).size(size).font(icons::ui(Weight::Bold)).line_height(1.25).width(Fill);
        column![line].extend(more.iter().map(|m| text(m.clone()).size(size * 0.56).color(theme::with_alpha(theme::text(), 0.78)).width(Fill).into())).spacing(4).into()
    });
    on_cover(&w.backdrop, column![row![picture, names].spacing(14).align_y(Center), space().height(Fill), column(lines).spacing(size * 0.6)])
}

pub fn listening(share: &Share) -> El<'static> {
    let f = &share.figures;
    let about = [
        count(f.plays as usize, "song played", "songs played"),
        count(f.different.1, "artist", "artists"),
        if f.streak.0 > 1 { format!("{} days in a row", f.streak.0) } else { count(f.new_songs, "new song", "new songs") },
    ];
    let lists = row![ranked("Top songs", &f.songs, &share.songs, false), ranked("Top artists", &f.artists, &share.artists, true)].spacing(12);
    let content = column![
        quiet(title(share.period), 17.0),
        heading(time(f.secs), 52.0),
        one_line(about.join("  ·  "), 14.0),
        space().height(Fill),
        bars(&f.over_time),
        space().height(Fill),
        lists,
    ];
    on_cover(&share.cover, content)
}

/// How much was heard over time; the first and the last with their names.
fn bars(all: &[(String, u64)]) -> El<'static> {
    const HEIGHT: f32 = 84.0;
    let most = all.iter().map(|(_, s)| *s).max().unwrap_or(0).max(1);
    let bars = row(all.iter().map(|(_, secs)| {
        let bar = container(space()).width(Fill).max_width(44).height(HEIGHT * *secs as f32 / most as f32).style(|_| container::Style {
            background: Some(theme::accent().into()),
            border: iced::Border { radius: iced::border::top(4.0), ..Default::default() },
            ..Default::default()
        });
        container(bar).width(Fill).height(HEIGHT).align_x(Center).align_y(Alignment::End).padding([0, 1]).into()
    }));
    let base = container(space()).width(Fill).height(1).style(theme::fill(theme::tint(0.2), 0.0));
    let name = |n: Option<&(String, u64)>| quiet(n.map(|(n, _)| n.clone()).unwrap_or_default(), 11.5);
    let names: El<'static> = if all.len() <= 12 {
        row(all.iter().map(|n| container(name(Some(n))).width(Fill).align_x(Center).into())).into()
    } else {
        row![name(all.first()).width(Fill), name(all.last())].into()
    };
    column![bars, base, space().height(5), names].into()
}

fn ranked(title: &'static str, all: &[Top], pictures: &[Option<Handle>], round: bool) -> El<'static> {
    const PICTURE: f32 = 40.0;
    let lines = all.iter().take(MOST).enumerate().map(|(i, t)| {
        let radius = if round { PICTURE / 2.0 } else { 7.0 };
        let picture: El<'static> = match pictures.get(i).cloned().flatten() {
            Some(h) => image(h).width(PICTURE).height(PICTURE).content_fit(ContentFit::Cover).border_radius(radius).into(),
            None => placeholder(icons::MUSIC_NOTE, PICTURE, radius),
        };
        let below = if round { time(t.secs) } else { t.by.clone() };
        let names = column![one_line(t.name.clone(), 13.5).weight(Weight::Semibold).width(Fill), quiet(below, 12.0)].width(Fill);
        row![container(quiet((i + 1).to_string(), 13.0)).width(12).align_x(Alignment::End), picture, names].spacing(10).align_y(Center).into()
    });
    let list = column![one_line(title, 14.0).weight(Weight::Bold), space().height(2)].extend(lines).spacing(9);
    container(list).padding(14).width(Fill).height(302).style(theme::fill(theme::tint(0.07), 14.0)).into()
}

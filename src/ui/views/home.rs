//! The Home page and the card grids of artists, albums and genres.

use iced::font::Weight;
use iced::widget::{button, column, container, hover, mouse_area, row, scrollable, space};
use iced::{Alignment, Center, Fill, Point, Rectangle, Size};

use super::songs::{list_height, thin};
use super::{chip, cover, group_cover, heading, labelled, one_line, quiet, text, El};
use crate::app::{count, App, Group, Menu, Message, Page, SongRef, LIST_ID};
use crate::ui::widgets::placed::{Place, Placed};
use crate::ui::{icons, theme};

const GAP: f32 = 18.0;
const SIDE: f32 = 24.0;

/// Rows of cards that fill the page, `n` on each.
#[derive(Clone, Copy)]
struct Rows {
    n: usize,
    /// How wide each card is.
    size: f32,
}

impl Rows {
    fn on(app: &App, page_width: f32) -> Self {
        let width = page_width - 2.0 * SIDE;
        let want = if app.cfg.density == "compact" { 124.0 } else { 150.0 };
        let n = (((width + GAP) / (want + GAP)).floor() as usize).max(2);
        Rows { n, size: (width - GAP * (n - 1) as f32) / n as f32 }
    }

    /// A row's height, with the names and the gap below them.
    fn height(self) -> f32 {
        self.size + 54.0 + GAP
    }

    fn place(self, i: usize) -> Point {
        Point::new((i % self.n) as f32 * (self.size + GAP), (i / self.n) as f32 * self.height())
    }
}

/// The rows as they were and as they will be, while the page gets wider or
/// narrower, and how far that is.
struct Cards {
    from: Rows,
    to: Rows,
    done: f32,
}

/// How wide the cards are right now.
pub fn card_size(app: &App) -> f32 {
    Cards::of(app).size()
}

impl Cards {
    fn of(app: &App) -> Self {
        let (from, done) = app.glide.progress();
        let to = Rows::on(app, app.page_width());
        let from = if done < 1.0 { Rows { size: app.card_size, ..Rows::on(app, app.page_width_in(from)) } } else { to };
        Cards { from, to, done }
    }

    fn mix(&self, get: impl Fn(Rows) -> f32) -> f32 {
        let (from, to) = (get(self.from), get(self.to));
        if self.done < 1.0 { from + (to - from) * self.done } else { to }
    }

    fn size(&self) -> f32 {
        self.mix(|r| r.size)
    }

    /// Cards number `first` and on, each on its way from the old place to
    /// the new. (Those of a single row go on past the page's edge.)
    fn show<'a>(&self, first: usize, cards: Vec<El<'a>>, height: f32) -> El<'a> {
        let size = Size::new(self.size(), self.mix(Rows::height));
        let place = |i| Rectangle::new(Point::new(self.mix(|r| r.place(i).x).round(), self.mix(|r| r.place(i).y).round()), size);
        let places: Vec<Rectangle> = (first..first + cards.len()).map(place).collect();
        // On the way to other rows they pass over one another.
        let crossing = self.done < 1.0 && self.from.n != self.to.n;
        Placed::new(cards, height, move |room| {
            let within = crossing.then_some(Rectangle::with_size(room));
            places.iter().map(|&at| Place { at, within, again: None }).collect()
        })
        .into()
    }

    fn in_one_row(self) -> Self {
        let one = |r: Rows| Rows { n: usize::MAX, ..r };
        Cards { from: one(self.from), to: one(self.to), ..self }
    }
}

/// A cover with a name under it, and a play button while pointed at.
fn card<'a>(picture: El<'a>, title: String, below: String, size: f32, open: Message, play: Message, menu: Menu, round: bool) -> El<'a> {
    let play = container(button(icons::filled(icons::PLAY_ARROW, 26.0)).padding(10).style(theme::primary).on_press(play)).width(size).height(size).padding(10).align_x(Alignment::End).align_y(Alignment::End);
    let words = column![one_line(title, 14.0).weight(Weight::Semibold), quiet(below, 12.5)].width(size).align_x(if round { Center } else { Alignment::Start });
    let body = column![hover(picture, play), words].spacing(8);
    mouse_area(button(body).padding(0).style(|_, _| button::Style { text_color: theme::text(), ..Default::default() }).on_press(open)).on_right_press(Message::OpenMenu(menu)).into()
}

fn song_card<'a>(app: &'a App, song: &SongRef, size: f32, from: &Page) -> El<'a> {
    let path = song.path().to_path_buf();
    let play = Message::PlayFrom(from.clone(), Some(path.clone()));
    card(cover(app, song.path(), size, theme::small_radius()), song.title.clone(), song.artist.clone(), size, play.clone(), play, Menu::Songs(vec![path]), false)
}

fn group_card<'a>(app: &'a App, g: &Group, size: f32, page: fn(String) -> Page) -> El<'a> {
    let here = page(g.name.clone());
    let is_album = matches!(here, Page::Album(_));
    let below = if is_album { g.artist.clone() } else { count(g.count, "song", "songs") };
    let round = matches!(here, Page::Artist(_));
    let radius = if round { size / 2.0 } else { theme::small_radius() };
    card(group_cover(app, g, size, radius), g.name.clone(), below, size, Message::Go(here.clone()), Message::PlayFrom(here.clone(), None), Menu::Group(here), round)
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

    let cards = Cards::of(app);
    // One more while the page's edge is moving and cuts one off.
    let n = cards.from.n.max(cards.to.n) + usize::from(cards.done < 1.0);
    let size = cards.size();
    let cards = cards.in_one_row();
    let mut page = column![].spacing(30).padding(SIDE).width(Fill);
    let mut top = row![heading(hello, 28.0).width(Fill)].spacing(10).align_y(Center);
    if !app.library.is_empty() {
        top = top.push(labelled(icons::SHUFFLE, "Shuffle all", theme::primary, Message::ShufflePage(Page::Songs)));
    }
    page = page.push(top);

    for id in &app.cfg.home_sections {
        let see_all = |p: Page| Message::Go(p);
        let (row_of, all): (Vec<El<'_>>, Page) = match id.as_str() {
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
        if row_of.is_empty() {
            continue;
        }
        let head = row![heading(section_name(id), 19.0).width(Fill), chip("See all", false, see_all(all))].align_y(Center);
        page = page.push(column![head, cards.show(0, row_of, size + 44.0)].spacing(14));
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
    let cards = Cards::of(app);
    let size = cards.size();
    let is_artists = app.page == Page::Artists;
    let hidden = app.hidden.iter().filter(|(_, artist)| *artist == is_artists).count();
    let mut head = row![heading(title, 28.0).width(Fill), quiet(groups.len().to_string(), 14.0)].spacing(12).align_y(Center).height(HEAD);
    if app.looking_up && !is_artists && !groups.is_empty() {
        head = head.push(quiet("Looking for more…", 13.0));
    }
    if hidden > 0 && app.page != Page::Genres {
        head = head.push(chip(format!("Show {hidden} hidden"), false, Message::Unhide));
    }
    if groups.is_empty() {
        let (say, more) = match app.page {
            _ if !app.scanned => ("Loading your music…", ""),
            Page::Artists => ("No artists yet", "They show up as you add music."),
            _ if app.looking_up => ("Looking for them…", "They show up here in a moment."),
            Page::Albums => ("No albums yet", "Right-click a song, then “Edit details”, to say which one it is on."),
            _ => ("No genres yet", "Right-click a song, then “Edit details”, to give it one."),
        };
        let empty = column![icons::icon(icons::ALBUM, 44.0).color(theme::overlay0()), heading(say, 17.0), text(more).size(13.5).color(theme::subtext()).center()].spacing(8).align_x(Center);
        return column![head, container(empty).center_x(Fill).padding([60, 24])].padding([0.0, SIDE]).into();
    }
    let height = cards.mix(|r| groups.len().div_ceil(r.n) as f32 * r.height());
    // Those that come into view or leave it, too.
    let seen = [cards.from, cards.to].map(|r| {
        let row = |y: f32| ((y - HEAD) / r.height()).max(0.0) as usize * r.n;
        (row(app.scroll), row(app.scroll + list_height(app)) + r.n)
    });
    let first = seen[0].0.min(seen[1].0).min(groups.len());
    let last = seen[0].1.max(seen[1].1).min(groups.len());
    let shown = groups[first..last].iter().map(|g| group_card(app, g, size, page)).collect();
    let content = column![head, cards.show(first, shown, height)].padding([0.0, SIDE]).width(Fill);
    let list = scrollable(content).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar);
    list.on_scroll(|v| Message::Scrolled(v.absolute_offset().y)).into()
}

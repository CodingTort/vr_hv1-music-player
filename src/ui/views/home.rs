//! The Home page and the card grids of artists, albums and genres.

use iced::font::Weight;
use iced::widget::{button, column, container, hover, mouse_area, row, scrollable, space};
use iced::{Alignment, Center, Fill, Point, Rectangle, Size};

use super::songs::{list_height, thin};
use super::{chip, collage, cover, group_cover, heading, labelled, one_line, quiet, text, El};
use crate::app::{count, App, Group, Menu, Message, Page, SongRef, LIST_ID};
use crate::mixes::Mix;
use crate::ui::widgets::placed::{Place, Placed};
use crate::ui::{icons, theme};

const GAP: f32 = 18.0;
const SIDE: f32 = 24.0;
/// The name of a page of cards.
const HEAD: f32 = 84.0;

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
        let want = app.cfg.card_size.clamp(90.0, 300.0) * if app.cfg.density == "compact" { 0.83 } else { 1.0 };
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
pub struct Cards {
    from: Rows,
    to: Rows,
    done: f32,
}

/// How wide the cards are right now.
pub fn card_size(app: &App) -> f32 {
    Cards::of(app).size()
}

impl Cards {
    pub fn of(app: &App) -> Self {
        let (from, done) = app.glide.progress();
        let to = Rows::on(app, app.page_width());
        let from = if done < 1.0 { Rows { size: app.card_size, ..Rows::on(app, app.page_width_in(from)) } } else { to };
        Cards { from, to, done }
    }

    fn mix(&self, get: impl Fn(Rows) -> f32) -> f32 {
        let (from, to) = (get(self.from), get(self.to));
        if self.done < 1.0 { from + (to - from) * self.done } else { to }
    }

    pub fn size(&self) -> f32 {
        self.mix(|r| r.size)
    }

    /// A page of `count` cards under `head`. Like the song lists, only what
    /// is in view is built.
    pub fn page<'a>(&self, app: &'a App, head: El<'a>, count: usize, card: impl Fn(usize) -> El<'a>) -> El<'a> {
        let height = self.mix(|r| count.div_ceil(r.n) as f32 * r.height());
        // Those that come into view or leave it, too.
        let seen = [self.from, self.to].map(|r| {
            let row = |y: f32| ((y - HEAD) / r.height()).max(0.0) as usize * r.n;
            (row(app.scroll), row(app.scroll + list_height(app)) + r.n)
        });
        let first = seen[0].0.min(seen[1].0).min(count);
        let last = seen[0].1.max(seen[1].1).min(count);
        let content = column![container(head).height(HEAD).align_y(Center), self.show(first, (first..last).map(card).collect(), height)].padding([0.0, SIDE]).width(Fill);
        let list = scrollable(content).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar);
        list.on_scroll(|v| Message::Scrolled(v.absolute_offset().y)).into()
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
pub fn card<'a>(picture: El<'a>, title: String, below: String, size: f32, open: Message, play: Message, menu: Option<Menu>, round: bool) -> El<'a> {
    let play = container(button(icons::filled(icons::PLAY_ARROW, 26.0)).padding(10).style(theme::primary).on_press(play)).width(size).height(size).padding(10).align_x(Alignment::End).align_y(Alignment::End);
    let words = column![one_line(title, 14.0).weight(Weight::Semibold), quiet(below, 12.5)].width(size).align_x(if round { Center } else { Alignment::Start });
    let body = column![hover(picture, play), words].spacing(8);
    let card = button(body).padding(0).style(|_, _| button::Style { text_color: theme::text(), ..Default::default() }).on_press(open);
    match menu {
        Some(menu) => mouse_area(card).on_right_press(Message::OpenMenu(menu)).into(),
        None => card.into(),
    }
}

fn song_card<'a>(app: &'a App, song: &SongRef, size: f32, from: &Page) -> El<'a> {
    let path = song.path().to_path_buf();
    let play = Message::PlayFrom(from.clone(), Some(path.clone()));
    card(cover(app, song.path(), size, theme::small_radius()), song.title.clone(), song.artist.clone(), size, play.clone(), play, Some(Menu::Songs(vec![path])), false)
}

/// A song from YouTube that goes with what is played most.
fn new_card<'a>(app: &'a App, song: &SongRef, size: f32) -> El<'a> {
    let play = Message::PlayGuest(song.clone());
    let path = song.path().to_path_buf();
    card(cover(app, song.path(), size, theme::small_radius()), song.title.clone(), song.artist.clone(), size, play.clone(), play, Some(Menu::Songs(vec![path])), false)
}

fn group_card<'a>(app: &'a App, g: &Group, size: f32, page: fn(String) -> Page) -> El<'a> {
    let here = page(g.name.clone());
    let is_album = matches!(here, Page::Album(_));
    let below = if is_album { g.artist.clone() } else { count(g.count, "song", "songs") };
    let round = matches!(here, Page::Artist(_));
    let radius = if round { size / 2.0 } else { theme::small_radius() };
    card(group_cover(app, g, size, radius), g.name.clone(), below, size, Message::Go(here.clone()), Message::PlayFrom(here.clone(), None), Some(Menu::Group(here)), round)
}

fn mix_card<'a>(app: &'a App, mix: &'a Mix, size: f32) -> El<'a> {
    let here = Page::Mix(mix.name.clone());
    card(collage(app, &mix.songs, size, theme::small_radius()), mix.name.clone(), mix.who(), size, Message::Go(here.clone()), Message::PlayFrom(here, None), Some(Menu::Mix(mix.name.clone())), false)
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
        _ if !app.cfg.greeting.trim().is_empty() => app.cfg.greeting.as_str(),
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
            button(quiet("Coming from Spotify or another player?", 13.0)).padding([8, 14]).style(theme::ghost).on_press(Message::FromElsewhere),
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

    let mut released = (!app.new_releases.is_empty()).then(|| {
        let shown = app.new_releases.iter().take(n).map(|r| super::releases::new_card(app, r, size)).collect();
        column![heading("New releases", 19.0), quiet("By artists in your music", 12.5), space().height(12), cards.show(0, shown, size + 44.0)]
    });
    let mut mixes = (!app.mixes.is_empty()).then(|| {
        let shown = app.mixes.iter().take(n).map(|m| mix_card(app, m, size)).collect();
        column![heading("Made for you", 19.0), quiet("Mixes of your own songs, new every day", 12.5), space().height(12), cards.show(0, shown, size + 44.0)]
    });
    let mut new = (app.cfg.discover && !app.discover.is_empty()).then(|| {
        let songs = app.discover.iter().take(n).map(|s| new_card(app, s, size)).collect();
        let anew: El<'_> = if app.discovering { quiet("Looking…", 13.0).into() } else { chip("Others", false, Message::Discover(true)) };
        let head = row![column![heading("New for you", 19.0), quiet("From YouTube, picked to go with what you play most", 12.5)].width(Fill), anew].align_y(Center);
        column![head, cards.show(0, songs, size + 44.0)].spacing(14)
    });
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
        // From the second place on.
        page = page.push(mixes.take()).push(new.take()).push(released.take());
    }
    page = page.push(mixes).push(new).push(released);
    scrollable(page).id(LIST_ID).width(Fill).height(Fill).direction(thin()).style(theme::scrollbar).into()
}

/// All artists, albums or genres.
pub fn grid(app: &App) -> El<'_> {
    let (title, groups, page): (_, _, fn(String) -> Page) = match app.page {
        Page::Artists => ("Artists", &app.artists, Page::Artist),
        Page::Albums => ("Albums", &app.albums, Page::Album),
        _ => ("Genres", &app.genres, Page::Genre),
    };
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
    cards.page(app, head.into(), groups.len(), |i| group_card(app, &groups[i], size, page))
}

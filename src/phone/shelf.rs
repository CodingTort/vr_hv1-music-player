//! What the app on the phone asks for: the library, lyrics, pictures, and
//! songs from YouTube.

use std::path::Path;

use serde_json::{json, Value};

use super::{Ctx, Event, Look};
use crate::lyrics::{self, Extra, Lyrics, Query, Want};
use crate::pictures::Picture;
use crate::queue::SongRef;
use crate::{persist, stream, youtube};

/// A song's number between the two: the same as long as the file stays where
/// it is. (Browsers count exactly up to 53 bits.)
pub fn id(path: &Path) -> i64 {
    (lyrics::fnv1a(path.to_string_lossy().as_bytes()) >> 11) as i64
}

pub fn key(path: &Path) -> String {
    id(path).to_string()
}

pub fn describe(s: &SongRef) -> Value {
    let guest = stream::is_guest(s.path()).then(|| s.track.yt_id.clone()).flatten();
    json!({ "k": key(s.path()), "t": s.title, "a": s.artist, "l": s.album, "g": s.genre, "d": s.duration.as_secs(), "yt": guest })
}

/// Everything there is, with short names: a library may be large.
pub fn library(ctx: &Ctx) -> Value {
    let (songs, version) = {
        let s = ctx.shared.lock().unwrap();
        (s.songs.clone(), s.shelf)
    };
    let added = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let cfg = crate::config::get();
    let names = persist::playlist_names();
    let mixes = if cfg.mixes { crate::mixes::of(&songs) } else { Vec::new() };
    let mixes: Vec<(&String, String, Vec<String>)> = mixes.iter().map(|m| (&m.name, m.who(), m.songs.iter().map(|s| key(s.path())).collect())).collect();
    persist::get(|db| {
        let list: Vec<Value> = songs
            .iter()
            .map(|s| {
                let mut v = describe(s);
                v["n"] = json!(db.play_counts.get(s.path()).copied().unwrap_or(0));
                v["h"] = json!(db.favorites.contains(s.path()));
                v["m"] = json!(added(s.path()));
                v["o"] = json!([s.track.disc_number, s.track.track_number]);
                v["u"] = json!(db.unwanted.contains(s.path()) || db.unwanted_artists.contains(&s.artist.to_lowercase()));
                v
            })
            .collect();
        let playlists: Vec<(&String, Vec<String>)> = names.iter().filter_map(|n| Some((n, db.playlists.get(n)?.iter().map(|p| key(p)).collect()))).collect();
        let recent: Vec<String> = db.recently_played.iter().map(|(p, _)| key(p)).collect();
        // The artists that have a picture of their own.
        let artists: std::collections::BTreeSet<String> = songs.iter().map(|s| s.artist.to_lowercase()).collect();
        let faces: Vec<String> = artists.into_iter().filter(|a| !db.covers_for_artists.contains(a) && Picture::Artist(a.clone()).is_here()).collect();
        let shown = json!({ "above": cfg.lyrics_furigana || cfg.lyrics_pinyin_above, "read": cfg.lyrics_pronunciation, "translate": cfg.lyrics_translation });
        json!({ "v": version, "songs": list, "playlists": playlists, "mixes": mixes, "recent": recent, "faces": faces, "own": db.own_pictures, "hidden": db.hidden_artists_albums, "lyrics": shown })
    })
}

/// Keys of the songs that fit, best first; and songs in whose lyrics it is.
pub fn search(ctx: &Ctx, text: &str) -> Value {
    let (songs, index) = {
        let s = ctx.shared.lock().unwrap();
        (s.songs.clone(), s.index.clone().unwrap_or_default())
    };
    let plays = persist::get(|db| db.play_counts.clone());
    let found = index.find(&songs, text, crate::search::Field::All, |p| plays.get(p).copied().unwrap_or(0));
    let lines: Vec<_> = found.lines.iter().map(|(s, line)| json!([key(s.path()), line])).collect();
    let is_meant = index.meant(text);
    let meant = |name: fn(&SongRef) -> &String| {
        let names: std::collections::BTreeSet<&String> = songs.iter().map(name).collect();
        names.into_iter().filter(|n| !n.is_empty() && is_meant(n)).take(12).collect::<Vec<_>>()
    };
    json!({ "songs": found.songs.iter().map(|s| key(s.path())).collect::<Vec<_>>(), "lines": lines, "artists": meant(|s| &s.artist), "albums": meant(|s| &s.album) })
}

/// A song's lyrics with everything the listener wants with them.
/// `want`: "above", "read" and "translate".
pub async fn lyrics(song: &SongRef, want: &str) -> Value {
    let q = Query::from(&song.track);
    let sheet = lyrics::load(q.clone()).await;
    let offset = persist::lyrics_offset(&song.track.path);
    let lines = match &sheet.lyrics {
        Lyrics::Synced(l) | Lyrics::Plain(l) => l.clone(),
        Lyrics::Instrumental => return json!({ "note": "Instrumental" }),
        Lyrics::Error(e) => return json!({ "error": e }),
        _ => return json!({ "note": "No lyrics for this song" }),
    };
    let above = if sheet.lang == Some("zh") { Want::PinyinAbove } else { Want::Furigana };
    let offered: Vec<&str> = [("above", above), ("read", Want::Pronunciation), ("translate", Want::Translation)].into_iter().filter(|(_, w)| lyrics::offers(sheet.lang, *w)).map(|(n, _)| n).collect();
    let ask = |name: &str, w: Want| {
        let wanted = want.split(',').any(|x| x == name) && offered.contains(&name);
        let (sheet, q) = (&sheet, q.clone());
        async move { if wanted { lyrics::extra(sheet, q, w).await.ok() } else { None } }
    };
    let extras = tokio::join!(ask("above", above), ask("read", Want::Pronunciation), ask("translate", Want::Translation));
    let mut readings = None;
    let mut below: [Vec<String>; 2] = Default::default();
    for extra in [extras.0, extras.1, extras.2].into_iter().flatten() {
        match extra {
            Extra::Readings(r) => readings = Some(r),
            Extra::Pronunciation(l) => below[0] = l,
            Extra::Translation(_, l) => below[1] = l,
        }
    }
    let lines: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let pieces: Option<Vec<Value>> = readings.as_ref().and_then(|r| r.get(i)).filter(|p| p.iter().any(|p| p.reading.is_some())).map(|p| p.iter().map(|p| json!([p.text, p.reading])).collect());
            let under = |n: usize| below[n].get(i).filter(|t| !t.is_empty());
            json!([l.time.as_secs_f64() + offset as f64, l.text, pieces, under(0), under(1)])
        })
        .collect();
    json!({ "synced": matches!(sheet.lyrics, Lyrics::Synced(_)), "lang": sheet.lang, "offers": offered, "lines": lines })
}

/// What YouTube finds. Songs that are in the library already stand for
/// themselves.
pub async fn from_youtube(ctx: &Ctx, text: &str) -> Value {
    let results = match youtube::search(text, 20).await {
        Ok(r) => r,
        Err(e) => return json!({ "error": e }),
    };
    let songs = {
        let mut s = ctx.shared.lock().unwrap();
        let found = stream::songs(&results, &s.songs);
        s.known.extend(found.iter().map(|t| (key(t.path()), t.clone())));
        found
    };
    json!({ "songs": songs.iter().map(describe).collect::<Vec<_>>() })
}

/// Songs that go with this one.
pub async fn radio(ctx: &Ctx, song: SongRef) -> Value {
    let library = ctx.shared.lock().unwrap().songs.clone();
    match stream::radio(song.clone(), library).await {
        Ok(mut found) => {
            found.retain(|s| s.path() == song.path() || !crate::queue::is_unwanted(s));
            ctx.shared.lock().unwrap().known.extend(found.iter().map(|t| (key(t.path()), t.clone())));
            json!({ "songs": found.iter().map(describe).collect::<Vec<_>>() })
        }
        Err(e) => json!({ "error": e }),
    }
}

/// Puts a song from YouTube into the music folder.
pub async fn add(ctx: &Ctx, id: &str) -> Value {
    if !youtube::is_id(id) {
        return json!({ "error": "not a YouTube video" });
    }
    match youtube::download(&format!("https://www.youtube.com/watch?v={id}")).await {
        Ok(_) => {
            let _ = ctx.events.send(Event::Added);
            json!({ "ok": true })
        }
        Err(e) => json!({ "error": e }),
    }
}

/// A song's picture as a JPEG file: small, for a line in a list, or large.
pub async fn cover(song: SongRef, large: bool) -> Option<Vec<u8>> {
    if stream::is_guest(song.path()) {
        return std::fs::read(stream::picture(song.path(), large).await?).ok();
    }
    tokio::task::spawn_blocking(move || {
        let size = if large { 720 } else { 160 };
        let path = song.path();
        let changed = std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        let file = crate::system::cache_dir().join(format!("phone/{}-{changed}-{size}.jpg", key(path)));
        if let Ok(b) = std::fs::read(&file) {
            return Some(b);
        }
        let picture = image::load_from_memory(&crate::library::scanner::load_cover(path)?).ok()?;
        jpeg(crate::cover::square_cover(&picture, size), &file)
    })
    .await
    .ok()?
}

fn jpeg(px: image::RgbaImage, file: &Path) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&image::DynamicImage::ImageRgba8(px).to_rgb8()).ok()?;
    let _ = std::fs::create_dir_all(file.parent()?).and_then(|_| std::fs::write(file, out.get_ref()));
    Some(out.into_inner())
}

/// The icon for the home screen: iPhones want one without see-through parts.
pub fn icon(size: u32, look: Look) -> Option<Vec<u8>> {
    let tux = image::load_from_memory(super::ICON).ok()?;
    let inner = size * 7 / 10;
    let tux = tux.resize(inner, inner, image::imageops::FilterType::CatmullRom).to_rgba8();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let ground = |c: iced::Color, k: f32| [byte(c.r * k), byte(c.g * k), byte(c.b * k)];
    // From the accent colour down to a darker one.
    let (top, bottom) = (ground(look.accent, 1.0), ground(look.accent, 0.55));
    let mut out = image::RgbaImage::from_fn(size, size, |_, y| {
        let t = y as f32 / size as f32;
        let mix = |i: usize| (top[i] as f32 * (1.0 - t) + bottom[i] as f32 * t) as u8;
        image::Rgba([mix(0), mix(1), mix(2), 255])
    });
    image::imageops::overlay(&mut out, &tux, ((size - tux.width()) / 2) as i64, ((size - tux.height()) / 2) as i64);
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(out).to_rgb8().write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

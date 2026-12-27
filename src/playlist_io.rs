//! Playlists as files. Written as a tiny table of YouTube ids to carry them
//! to another machine: `youtube_id,title,artist`, one song per row. The id is
//! what matters; title and artist keep the file readable and let songs that
//! didn't come from YouTube still be matched by name.
//!
//! Read is much more: what Spotify (by Exportify), Apple Music, YouTube
//! Music, TuneMyMusic, Soundiiz and other players write.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::fit;
use crate::library::models::Track;
use crate::library::scanner::youtube_id;
use crate::lyrics::{clean_song, normalize};
use crate::queue::SongRef;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// 0 if the file doesn't say.
    pub secs: u32,
    /// Its place in the list it is from.
    pub at: usize,
}

/// The songs of a file, or of one playlist in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    /// Empty if the file doesn't say.
    pub name: String,
    pub rows: Vec<Row>,
}

pub const HEADER: &str = "youtube_id,title,artist";

pub fn to_csv<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for t in tracks {
        let fields = [t.yt_id.as_deref().unwrap_or(""), t.title.as_str(), t.artist.as_str()];
        out.push_str(&fields.map(quote).join(","));
        out.push('\n');
    }
    out
}

fn quote(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

// ── Reading ───────────────────────────────────────────────────────────────────

/// The playlists in a file. Those without a name are called like the file.
pub fn open(path: &Path) -> Result<Vec<List>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
    let mut lists = read(&bytes);
    // Google calls the file of a playlist "Rain-videos.csv".
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stem = ["-videos", " videos"].iter().find_map(|end| stem.strip_suffix(end)).unwrap_or(&stem).trim();
    for list in lists.iter_mut().filter(|l| l.name.trim().is_empty()) {
        list.name = if stem.is_empty() { "Imported".into() } else { stem.into() };
    }
    if lists.is_empty() { Err("No songs in that file".into()) } else { Ok(lists) }
}

/// Lenient: bare ids or links, or "Artist - Title", one per line, work too.
fn read(bytes: &[u8]) -> Vec<List> {
    let text = decode(bytes);
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    if first.trim_start().starts_with(['{', '[']) {
        return some(serde_json::from_str(&text).map(|json| spotify(&json)).unwrap_or_default());
    }
    if text.contains("<plist") {
        return some(apple(&text));
    }
    if text.contains("#EXTINF:") || first.starts_with("#EXTM3U") {
        return some(vec![List { name: String::new(), rows: m3u(&text) }]);
    }
    let separator = ['\t', ';', ','].into_iter().rev().max_by_key(|s| first.matches(*s).count()).unwrap_or(',');
    let table = table(&text, separator);
    let names: Vec<String> = table.first().into_iter().flatten().map(|n| normalize(n)).collect();
    let column = |known: &[&str]| known.iter().find_map(|k| names.iter().position(|n| n == k));
    let id = column(&["youtubeid", "videoid", "youtubevideoid", "youtube", "songurl", "url", "link"]);
    let title = column(&["trackname", "title", "songtitle", "songname", "tracktitle", "name", "track", "song"]);
    if id.or(title).is_none() {
        return some(vec![List { name: String::new(), rows: plain(&text, separator) }]);
    }
    let artist = column(&["artistnames", "artistname", "artist", "artists", "artistname1", "trackartist"]);
    let time = column(&["durationms", "trackdurationms", "duration", "time", "length", "totaltime"]);
    let list = column(&["playlistname", "playlist"]);
    let mut lists: Vec<List> = Vec::new();
    for fields in table.iter().skip(1) {
        let get = |c: Option<usize>| c.and_then(|i| fields.get(i)).map(|f| f.trim().to_string()).unwrap_or_default();
        let row = Row { id: as_id(&get(id)), title: get(title), artist: get(artist).replace(';', ", "), secs: seconds(&get(time)), at: 0 };
        if row.id.is_empty() && row.title.is_empty() {
            continue;
        }
        let name = get(list);
        match lists.iter_mut().find(|l| l.name == name) {
            Some(l) => l.rows.push(row),
            None => lists.push(List { name, rows: vec![row] }),
        }
    }
    some(lists)
}

fn some(lists: Vec<List>) -> Vec<List> {
    lists.into_iter().filter(|l| !l.rows.is_empty()).collect()
}

/// Apple Music writes UTF-16, most others UTF-8.
fn decode(bytes: &[u8]) -> String {
    let wide = |pair: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|b| pair([b[0], b[1]])).collect::<Vec<_>>());
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    // (Older Macs end lines with \r alone.)
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n")
}

fn as_id(field: &str) -> String {
    if crate::youtube::is_id(field) { field.into() } else { youtube_id(field).unwrap_or_default() }
}

/// "3:25", 205 or 205000.
fn seconds(field: &str) -> u32 {
    if field.contains(':') {
        return field.split(':').try_fold(0, |sum, part| Some(sum * 60 + part.trim().parse::<u32>().ok()?)).unwrap_or(0);
    }
    let n = field.parse::<f64>().unwrap_or(0.0);
    (if n > 10_000.0 { n / 1000.0 } else { n }) as u32
}

/// Lines and fields; a quoted field may go on over several lines.
fn table(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut lines = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let line = lines.last_mut().unwrap();
        let field = line.last_mut().unwrap();
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            // (One inside a word is only a character.)
            '"' if field.trim().is_empty() => quoted = true,
            c if quoted => field.push(c),
            '\n' => lines.push(vec![String::new()]),
            c if c == separator => line.push(String::new()),
            c => field.push(c),
        }
    }
    lines.retain(|l| l.iter().any(|f| !f.trim().is_empty()));
    lines
}

/// `Playlist1.json` and `YourLibrary.json`, which Spotify sends to who asks
/// for their data.
fn spotify(json: &serde_json::Value) -> Vec<List> {
    let items = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
    let row = |v: &serde_json::Value| {
        let get = |names: [&str; 2]| names.iter().find_map(|n| v[n].as_str()).unwrap_or_default().to_string();
        Row { title: get(["trackName", "track"]), artist: get(["artistName", "artist"]), ..Row::default() }
    };
    let named = |rows: Vec<Row>| rows.into_iter().filter(|r| !r.title.is_empty()).collect();
    let mut lists: Vec<List> = items(&json["playlists"])
        .iter()
        .map(|p| List {
            name: p["name"].as_str().unwrap_or_default().into(),
            rows: named(items(&p["items"]).iter().map(|i| row(if i["track"].is_object() { &i["track"] } else { &i["localTrack"] })).collect()),
        })
        .collect();
    lists.push(List { name: "Liked on Spotify".into(), rows: named(items(&json["tracks"]).iter().map(row).collect()) });
    lists
}

/// The XML that Apple Music and iTunes write: all the songs, then the
/// playlists with the numbers of theirs.
fn apple(text: &str) -> Vec<List> {
    let value = |part: &str, key: &str| {
        let after = part.split_once(&format!("<key>{key}</key>"))?.1.split_once('>')?.1;
        let plain = after.split_once('<')?.0.replace("&#38;", "&").replace("&#60;", "<").replace("&#62;", ">");
        Some(plain.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    };
    let number = |part: &str| part.split_once('>').and_then(|(_, rest)| Some(rest.split_once('<')?.0.to_string())).unwrap_or_default();
    let (songs, lists) = text.split_once("<key>Playlists</key>").unwrap_or((text, ""));
    let songs: HashMap<String, Row> = songs
        .split("<key>Track ID</key>")
        .skip(1)
        .map(|part| {
            let time = value(part, "Total Time").and_then(|t| t.parse::<u32>().ok()).unwrap_or(0);
            (number(part), Row { title: value(part, "Name").unwrap_or_default(), artist: value(part, "Artist").unwrap_or_default(), secs: time / 1000, ..Row::default() })
        })
        .collect();
    let parts: Vec<&str> = lists.split("<key>Playlist Items</key>").collect();
    let list = |two: &[&str]| {
        let name = two[0].rfind("<key>Name</key>").and_then(|i| value(&two[0][i..], "Name")).unwrap_or_default();
        let items = two[1].split_once("</array>").map_or(two[1], |(items, _)| items);
        List { name, rows: items.split("<key>Track ID</key>").skip(1).filter_map(|p| songs.get(&number(p)).cloned()).filter(|r| !r.title.is_empty()).collect() }
    };
    parts.windows(2).map(list).collect()
}

/// Without the names of columns: our own form, or a list somebody typed.
fn plain(text: &str, separator: char) -> Vec<Row> {
    let row = |fields: &Vec<String>| {
        let get = |i: usize| fields.get(i).map(|f| f.trim().to_string()).unwrap_or_default();
        let id = as_id(&get(0));
        if !id.is_empty() {
            return Row { id, title: get(1), artist: get(2), ..Row::default() };
        }
        let line = fields.join(&separator.to_string());
        match [" - ", " – ", " — ", "\t"].iter().find_map(|dash| line.split_once(dash)) {
            Some((artist, title)) => Row { title: title.trim().into(), artist: artist.trim().into(), ..Row::default() },
            None => Row { title: line.trim().into(), ..Row::default() },
        }
    };
    table(text, separator).iter().map(row).collect()
}

/// `#EXTINF:205,Artist - Title`, and below it where the song is.
fn m3u(text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut about = Row::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (time, name) = rest.split_once(',').unwrap_or((rest, ""));
            about = plain(name, '\0').pop().unwrap_or_default();
            about.secs = seconds(time.split(' ').next().unwrap_or_default());
        } else if !line.starts_with('#') {
            let mut row = std::mem::take(&mut about);
            row.id = youtube_id(line).unwrap_or_default();
            if row.title.is_empty() {
                let file = line.rsplit(['/', '\\']).next().unwrap_or(line);
                row = Row { id: row.id, secs: row.secs, ..plain(file.rsplit_once('.').map_or(file, |(name, _)| name), '\0').pop().unwrap_or_default() };
            }
            rows.push(row);
        }
    }
    rows
}

// ── Finding the songs ─────────────────────────────────────────────────────────

pub fn plain_title(title: &str) -> String {
    normalize(&clean_song(title))
}

/// The library, ready to be asked for many songs.
pub struct Shelf<'a> {
    by_id: HashMap<&'a str, &'a SongRef>,
    by_title: HashMap<String, Vec<&'a SongRef>>,
}

impl<'a> Shelf<'a> {
    pub fn new(library: &'a [SongRef]) -> Self {
        let mut by_title: HashMap<String, Vec<&SongRef>> = HashMap::new();
        for s in library {
            let (shown, said) = (plain_title(&s.title), plain_title(&s.track.title));
            if said != shown {
                by_title.entry(said).or_default().push(s);
            }
            by_title.entry(shown).or_default().push(s);
        }
        Shelf { by_id: library.iter().filter_map(|s| Some((s.track.yt_id.as_deref()?, s))).collect(), by_title }
    }

    /// The song that a row means: by its id, or by title and artist.
    pub fn find(&self, row: &Row) -> Option<&'a SongRef> {
        if let Some(s) = self.by_id.get(row.id.as_str()) {
            return Some(s);
        }
        let title = plain_title(&row.title);
        let same = self.by_title.get(&title).filter(|_| !title.is_empty())?;
        let by = |s: &&&SongRef| fit(&row.artist, &s.artist) > 0 || fit(&row.artist, &s.track.artist) > 0;
        // An artist may be written in other letters: Yorushika, ヨルシカ.
        // Then the length has to be right.
        let length = |s: &&&SongRef| row.artist.is_empty() || row.secs > 0 && (s.track.duration.as_secs() as i64 - row.secs as i64).abs() <= 3;
        same.iter().find(by).or_else(|| same.iter().find(length)).copied()
    }
}

/// The songs that seem to be there more than once, beside each other: the same
/// title by the same artist, or of the same length.
pub fn twice(library: &[SongRef]) -> Vec<SongRef> {
    let mut by_title: BTreeMap<String, Vec<&SongRef>> = BTreeMap::new();
    for s in library {
        by_title.entry(plain_title(&s.title)).or_default().push(s);
    }
    by_title.remove("");
    // (A video may have an introduction that the song itself doesn't have.)
    let same = |a: &SongRef, b: &SongRef| {
        let apart = a.track.duration.abs_diff(b.track.duration).as_secs();
        a.path() != b.path() && (apart <= 2 || apart <= 30 && fit(&a.artist, &b.artist) > 0)
    };
    by_title.values().flat_map(|songs| songs.iter().filter(|s| songs.iter().any(|o| same(s, o)))).map(|s| (*s).clone()).collect()
}

/// Makes a playlist of these songs. Those that the library doesn't have go
/// into it when they are added. How many it has now, and how many not.
pub fn make(name: &str, rows: Vec<Row>, library: &[SongRef]) -> (usize, usize) {
    let shelf = Shelf::new(library);
    let mut songs = Vec::new();
    let mut wanted: Vec<Row> = Vec::new();
    for (at, row) in rows.into_iter().enumerate() {
        match shelf.find(&row) {
            Some(s) => songs.push(s.path().to_path_buf()),
            None => wanted.push(Row { at, ..row }),
        }
    }
    let n = (songs.len(), wanted.len());
    crate::persist::write(|db| {
        db.playlists.insert(name.to_string(), songs);
        if !wanted.is_empty() {
            db.wanted.insert(name.to_string(), wanted);
        }
    });
    n
}

/// It is known now which video a song is that a playlist waits for.
pub fn found(playlist: &str, row: &Row, now: &Row) {
    crate::persist::write(|db| {
        if let Some(r) = db.wanted.get_mut(playlist).and_then(|rows| rows.iter_mut().find(|r| *r == row)) {
            r.clone_from(now);
        }
    });
}

/// The playlist doesn't wait for this song any more.
pub fn forget(playlist: &str, row: &Row) {
    crate::persist::write(|db| {
        if let Some(rows) = db.wanted.get_mut(playlist) {
            rows.retain(|r| r != row);
        }
        db.wanted.retain(|_, rows| !rows.is_empty());
    });
}

/// Puts songs that playlists were waiting for into them; how many.
pub fn fill(library: &[SongRef]) -> usize {
    let waiting = crate::persist::get(|db| db.wanted.clone());
    if waiting.is_empty() {
        return 0;
    }
    let shelf = Shelf::new(library);
    let mut n = 0;
    for (name, rows) in waiting {
        let mut here = Vec::new();
        let mut left = Vec::new();
        for row in rows {
            match shelf.find(&row) {
                // Where it was, but for those before it that are missing.
                Some(s) => here.push((row.at.saturating_sub(left.len()), s.path().to_path_buf())),
                None => left.push(row),
            }
        }
        if here.is_empty() {
            continue;
        }
        n += here.len();
        crate::persist::write(|db| {
            if let Some(list) = db.playlists.get_mut(&name) {
                for (at, path) in here {
                    if !list.contains(&path) {
                        list.insert(at.min(list.len()), path);
                    }
                }
                db.wanted.insert(name, left);
            }
            db.wanted.retain(|_, rows| !rows.is_empty());
        });
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, title: &str, artist: &str, secs: u32) -> Row {
        Row { id: id.into(), title: title.into(), artist: artist.into(), secs, at: 0 }
    }

    fn rows(text: &str) -> Vec<Row> {
        read(text.as_bytes()).remove(0).rows
    }

    fn track(id: Option<&str>, title: &str, artist: &str) -> Track {
        Track {
            id: 0,
            path: Default::default(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            track_number: None,
            disc_number: None,
            duration: Default::default(),
            genre: String::new(),
            year: None,
            play_count: 0,
            liked: false,
            date_played: None,
            yt_id: id.map(Into::into),
        }
    }

    #[test]
    fn round_trips_awkward_titles() {
        let tracks = [
            track(Some("abcDEF12345"), "Rain, Again", "Some \"Band\""),
            track(None, "夜の歌", "テスト歌手"),
        ];
        let csv = to_csv(&tracks);
        assert!(csv.starts_with("youtube_id,title,artist\n"));
        assert_eq!(rows(&csv), [row("abcDEF12345", "Rain, Again", "Some \"Band\"", 0), row("", "夜の歌", "テスト歌手", 0)]);
    }

    #[test]
    fn accepts_bare_ids_links_and_typed_lists() {
        assert_eq!(rows("abcDEF12345\n\nxyz_-987654\n").iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["abcDEF12345", "xyz_-987654"]);
        assert_eq!(rows("https://youtu.be/abcDEF12345\n")[0].id, "abcDEF12345");
        assert_eq!(rows("Ado - Odo\nYENA – Catch, Catch\nJust a title\n"), [row("", "Odo", "Ado", 0), row("", "Catch, Catch", "YENA", 0), row("", "Just a title", "", 0)]);
        assert!(read(b"\n \n").is_empty());
    }

    #[test]
    fn reads_what_other_players_write() {
        // Spotify by Exportify, then by TuneMyMusic: several playlists.
        let spotify = "\u{feff}\"Track URI\",\"Track Name\",\"Album Name\",\"Artist Name(s)\",\"Release Date\",\"Duration (ms)\"\r\nspotify:track:1,\"One, \"\"Two\"\"\",\"Al\nbum\",\"A;B\",2020,205000\r\n";
        assert_eq!(rows(spotify), [row("", "One, \"Two\"", "A, B", 205)]);
        let lists = read("Track name,Artist name,Album,Playlist name,Type,ISRC\nX,A,,Road,Playlist,\nY,B,,Rain,Playlist,\nZ,C,,Road,Playlist,\n".as_bytes());
        assert_eq!(lists.iter().map(|l| (l.name.as_str(), l.rows.len())).collect::<Vec<_>>(), [("Road", 2), ("Rain", 1)]);
        // Apple Music: tabs and UTF-16.
        let apple: Vec<u8> = [0xff, 0xfe].into_iter().chain("Name\tArtist\tComposer\tAlbum\tTime\r患者A\tAdo\t\t\t289\r".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(read(&apple)[0].rows, [row("", "患者A", "Ado", 289)]);
        // YouTube Music's own export, and Soundiiz.
        assert_eq!(rows("Video ID,Playlist Video Creation Timestamp\nabcDEF12345,2024-01-01\n")[0].id, "abcDEF12345");
        assert_eq!(rows("title;artist;album;isrc\nX;A;;\n"), [row("", "X", "A", 0)]);
        // Spotify's own files.
        let json = r#"{"playlists":[{"name":"Rain","items":[{"track":{"trackName":"X","artistName":"A"},"episode":null},{"track":null,"localTrack":{"trackName":"Y","artistName":"B"}}]}]}"#;
        assert_eq!(read(json.as_bytes()), [List { name: "Rain".into(), rows: vec![row("", "X", "A", 0), row("", "Y", "B", 0)] }]);
        assert_eq!(rows(r#"{"tracks":[{"artist":"A","album":"","track":"X"}]}"#), [row("", "X", "A", 0)]);
        assert!(read(b"{").is_empty());
        // Apple Music's XML.
        let xml = "<plist version=\"1.0\"><dict><key>Tracks</key><dict><key>7</key><dict><key>Track ID</key><integer>7</integer><key>Name</key><string>X &#38; Y</string><key>Artist</key><string>A</string><key>Total Time</key><integer>205000</integer></dict><key>9</key><dict><key>Track ID</key><integer>9</integer><key>Name</key><string>Z</string></dict></dict><key>Playlists</key><array><dict><key>Name</key><string>Rain</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>9</integer></dict><dict><key>Track ID</key><integer>7</integer></dict></array></dict></array></dict></plist>";
        assert_eq!(read(xml.as_bytes()), [List { name: "Rain".into(), rows: vec![row("", "Z", "", 0), row("", "X & Y", "A", 205)] }]);
        let m3u = "#EXTM3U\n#EXTINF:205,A - X, or Y\n/music/x.mp3\nC:\\Music\\B - Z.flac\n";
        assert_eq!(rows(m3u), [row("", "X, or Y", "A", 205), row("", "Z", "B", 0)]);
    }

    #[test]
    fn songs_are_found_by_name() {
        let song = crate::queue::tests::song;
        let library = [song("/1", "患者A", "Ado"), song("/2", "Hitchcock", "ヨルシカ"), song("/3", "Same", "X"), song("/4", "Same", "Y")];
        let found = |title: &str, artist: &str, secs| Shelf::new(&library).find(&row("", title, artist, secs)).map(|s| s.path().to_str().unwrap().to_string());
        let secs = library[1].track.duration.as_secs() as u32;
        assert_eq!(found("患者A (feat. Nobody)", "Ado, Giga", 0).as_deref(), Some("/1"));
        assert_eq!(found("hitchcock", "Yorushika", secs + 1).as_deref(), Some("/2"));
        assert_eq!(found("hitchcock", "Yorushika", secs + 30), None);
        assert_eq!(found("Same", "y", 0).as_deref(), Some("/4"));
        assert_eq!(found("", "Ado", 0), None);
    }

    #[test]
    fn songs_that_are_there_twice() {
        use crate::queue::tests::song;
        let long = |path: &str, title: &str, artist: &str, secs| {
            let mut s = (*song(path, title, artist)).clone();
            s.track.duration = std::time::Duration::from_secs(secs);
            std::sync::Arc::new(s)
        };
        let library = [
            long("/1", "患者A", "Ado", 289),
            long("/2", "Alone", "X", 200),
            long("/3", "患者A (Official Video)", "Ado", 301),
            // Another song of that name, and the same one with the artist in other letters.
            long("/4", "Alone", "Y", 240),
            long("/5", "alone", "エックス", 201),
        ];
        let found: Vec<_> = super::twice(&library).iter().map(|s| s.path().display().to_string()).collect();
        assert_eq!(found, ["/2", "/5", "/1", "/3"]);
    }

    #[test]
    fn finds_youtube_ids() {
        use crate::library::scanner::youtube_id;
        assert_eq!(youtube_id("https://www.youtube.com/watch?v=abcDEF12345").as_deref(), Some("abcDEF12345"));
        assert_eq!(youtube_id("https://music.youtube.com/watch?v=abcDEF12345&list=x").as_deref(), Some("abcDEF12345"));
        assert_eq!(youtube_id("https://youtu.be/abcDEF12345?t=3").as_deref(), Some("abcDEF12345"));
        assert_eq!(youtube_id("https://example.com/watch?v=abcDEF12345"), None);
        assert_eq!(youtube_id("no link here"), None);
    }
}

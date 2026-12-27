<div align="center">

<img src="assets/tux.png" width="96" alt="">

# vr_hv1's music player

**A fast music player for Linux, Windows and macOS, with synced lyrics in every language, music videos and YouTube:**
**on your desktop, in a terminal, and on your phone.** It shows up on your computer as *vr_hv1's Music Player*.

[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)
[![Platforms: Linux, Windows, macOS](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-blue.svg)](#installation)
[![Phone: iPhone and Android](https://img.shields.io/badge/phone-iPhone%20%26%20Android-cyan.svg)](#on-your-phone)

![Main window: the Home page, and synced lyrics with furigana and a translation](docs/screenshots/main.jpg)

</div>

An enhanced fork of [lavanda](https://github.com/sheep-farm/lavanda), for people who want what the big streaming
apps do well without what they do badly: your music stays yours, on your computer, without an account, ads or a
subscription, and the player looks and behaves the way you want it to.

## Contents

- [Highlights](#highlights)
- [Installation](#installation)
- [First steps](#first-steps)
- [Using it](#using-it)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [On your phone](#on-your-phone)
- [Terminal client](#terminal-client)
- [Settings file](#settings-file)
- [Desktop integration](#desktop-integration)
- [Privacy](#privacy)
- [Known limitations](#known-limitations)
- [Building it yourself](#building-it-yourself)
- [Contributing](#contributing)
- [Credits](#credits)
- [License](#license)

## Highlights

**Playing**
- **A shuffle that is one**: every song once, artists spread out, and what you heard lately comes later. (Or purely
  random, if you prefer.)
- **No gaps** between songs, or let them **flow into each other** for up to 12 seconds. All songs **equally loud**, a
  10-band **equaliser**, **speed** from half to double, a **sleep timer** that fades out, and the output of your choice.
- **It carries on where you left off**: the same queue, song and second. When the queue is over it stops, or goes on
  with songs that fit.
- **“Don't play this”** for a song or an artist, and it is really never played by itself again.
- **Mixes of your own songs**, new every day, songs from YouTube that go with what you play most, and new releases by
  your artists. Each can be switched off.

**Lyrics, in any language**
- **Synced lyrics** that glide along with the song, with a switch each for how a line is **pronounced** and what it
  **means**, in [more than 100 languages](#using-it).
- **Japanese** with furigana and romaji, **Chinese** with pinyin, **Korean** romanised, and a pronunciation line for
  Russian, Greek, Arabic, Hindi and many others. Only what your songs need is downloaded.
- **Wrong ones, or none?** Choose others from a list, or paste your own. Off by a second? Right-click the line that is
  being sung.
- **Share a line as a picture**, with the cover behind it.

**Song or video**
- **Switch between the song and its music video** (`v`) without a gap, from 144p up to 4K. Only the picture is
  streamed, in step with your own file.

![The video page with its quality menu](docs/screenshots/video.jpg)

**Your library**
- **Search that forgives**: without accents or apostrophes, with typos, Japanese typed in romaji, Chinese in pinyin, and
  words from the lyrics.
- **YouTube built in**: play a song at once, add it to your music, or paste the link of a playlist or album. Artists have a
  page with **everything they released**, by date.
- **Playlists from Spotify, Apple Music, YouTube Music, Deezer and others**: open the file, and songs you have are linked.
- **“Your listening”**: how long, which songs, artists and albums, at what times, for the last 7 or 30 days, this year or
  all time, whenever you want, and as a picture to share.
- Drag songs into playlists and into any order, find songs you have twice, edit tags, choose your own pictures for
  playlists, artists and albums. Deleted songs can be brought back for 3 days.

![Your listening: minutes, days, hours, and the most played songs, artists and albums](docs/screenshots/listening.jpg)

**Look and feel**
- **Make it yours**, live: 8 ready-made looks, 16 themes or your own colours, any accent or the cover's own, a
  picture, a gradient or the cover as the background, fonts, sizes, corners, the player on top or at the bottom, the
  lyrics left or right, four visualisers, a turning record as the cover, which buttons, pages and Home rows there are
  and in what order, your own greeting and all shortcuts. Send your look to a friend as one line of text. Every group of
  settings can go **back to its default**.
- A **mini player** (`i`) that stays above other windows, full screen (`F11`), a tray icon, media keys.
- **Light**: 1% of one processor core while playing, 4.5% with lyrics and visualiser running, and about 220 MB of
  memory (measured on a recent laptop). A library of 20,000 songs opens in under a second.

![Four of the looks: Paper, Record shop, Terminal and Stage](docs/screenshots/looks.jpg)

**On your phone and in a terminal**
- **An app for your iPhone or Android phone**, served by your own computer: your library, search, playlists, lyrics
  and YouTube, songs kept on the phone for the road, and a remote control for the computer.
- **`vrmusic`**, the same library in a terminal, also over SSH.

**Friends**
- Show what you listen to on your **Discord** profile, as with Spotify (off until you switch it on).

## Installation

Get the file for your system from the [releases page](https://github.com/CodingTort/vr_hv1-music-player/releases).

| System | File | |
|---|---|---|
| **Windows** 10 and 11 | `…-windows-setup.exe` | installs for you alone, needs no administrator |
| | `…-x86_64-windows.zip` | nothing to install: unpack it anywhere |
| **macOS** | `…-macos.dmg` | for Apple's and for Intel processors |
| **Debian, Ubuntu, Mint…** | `…_amd64.deb` | `sudo apt install ./vr-hv1-music-player_*.deb` |
| **Fedora, openSUSE…** | `….x86_64.rpm` | `sudo dnf install ./vr-hv1-music-player-*.rpm` |
| **Arch, CachyOS, Manjaro…** | `….pkg.tar.zst` | `sudo pacman -U vr-hv1-music-player-*.pkg.tar.zst` |
| **Any Linux** | `….AppImage` | make it executable and start it |
| | `…-linux.tar.gz` | unpack it and run `./install.sh` (to `~/.local`) |

The Linux files work on systems from 2020 on (glibc 2.31: Ubuntu 20.04, Debian 11 and newer), under Wayland and X11. For
ARM computers take those with `arm64` or `aarch64` in their names.

**The first start.** The programs aren't signed, as that costs money every year, so Windows and macOS stop them once:

- “Windows protected your PC”: choose **More info**, then **Run anyway**.
- “Apple could not verify…”: choose **Done** (not *Move to Trash*). Then open **System Settings › Privacy & Security**,
  scroll down, and choose **Open Anyway**.

**For YouTube** the player needs yt-dlp, FFmpeg and Deno. If your computer doesn't have them, it offers to fetch them
the first time (120 to 150 MB, only for the player). On Linux they can also come from your distribution.

> How well tested is it? Linux is where the player is made and used every day. The Windows and the Mac version pass the
> same automatic tests on real computers at GitHub, and were installed and tried there: playing music files, media keys,
> new songs, searching YouTube, the terminal client. The Linux files for ARM were started and played there too. Songs and
> videos from YouTube have only been played on Linux and in [Wine](https://www.winehq.org), because YouTube refuses
> GitHub's computers, and the phone app has been tried in a browser of a phone's size. Please
> [tell me](https://github.com/CodingTort/vr_hv1-music-player/issues) what doesn't work.

> The program is called `lavanda` because it shares its settings and library with the original project. If you are coming
> from lavanda, your library, playlists and settings carry over.

## First steps

1. Your songs belong in your **Music** folder; another one can be chosen in **Settings › Library**. New files show up by
   themselves.
2. No songs yet? Press `y` (or **Add music**), type a name or paste a link, and choose **Add to library**. With a click on
   a result of the search at the top, a song from YouTube plays without being added.
3. Coming from another player? **Settings › Library › Your playlists** opens the files it gives you:

| From | How to get the file |
|---|---|
| Spotify | [exportify.app](https://exportify.app), or **Download your data** in your account |
| Apple Music | on a computer: **File › Library › Export Playlist** |
| YouTube Music | nothing needed: paste the playlist's link under **Add music** (the playlist has to be public or unlisted) |
| Deezer, Tidal, Amazon… | [tunemymusic.com](https://www.tunemymusic.com) or [soundiiz.com](https://soundiiz.com), as CSV |

Songs you already have are linked. The others wait in the playlist, where each can be played from YouTube or added.

## Using it

**Search** (`/`) looks through titles, artists, albums and genres, and through the lyrics it has. Press Enter to look on
YouTube as well.

**Queue.** `u` shows what plays next. Drag songs to change the order, take them out with ×, or keep it all as a playlist.
Right-click a song anywhere for **Play next** and **Add to queue**.

**Sound.** `o` opens the output, the equaliser, the speed and the sleep timer. The rest is under **Settings › Sound &
playback**: the same loudness for all songs (measured as broadcasters do, without squashing the music), songs that
flow into each other, and what happens when the queue is over.

**Lyrics.** Press `k`. They come from a `.lrc` file next to the song, the file's embedded lyrics,
[LRCLIB](https://lrclib.net), or the captions of the song's video. Click a line to jump there; after you scroll, they
follow the song again 10 seconds later. **Other lyrics…** under them lets you search, or paste some from anywhere.
Right-click a line to share it as a picture, to copy it, or to say that it is being sung right now, if they are early or
late.

**Pronunciation and translation.** The switches under the lyrics show what the song's language offers:
**Translation** (`g`), **Romaji** / **Pinyin** / **Romaja** / **Pronunciation** (`j`), and **Furigana** or
**Pinyin above** for readings over the characters. The language to translate to is your system's unless you
pick another in **Settings › Lyrics & languages**, where you also find font, size and alignment, and what was downloaded for
each language.

![The Now Playing page: a song with furigana, romaji and an English translation](docs/screenshots/now-playing.jpg)

**Videos.** Press `v`, or switch between **Song** and **Video** on the Now Playing page (`t`). On **Auto** the picture fits
the size it is shown in. Songs from YouTube know their video; for other files there is none. If the picture runs ahead of
Bluetooth headphones, hold it back in **Settings › Video**.

**Artists, albums and genres.** Songs from YouTube come without album and genre: they are looked up in Apple's music
catalogue. Your files don't change, and what you type in yourself (**Edit details**, `e`) always counts more. **All
releases** on an artist's page shows everything they brought out; songs from it can be played or added. To choose
another picture, to hide or to delete something, right-click it. **Settings › Library** brings back what was deleted.

**Playlists.** Drag songs onto them, and drag them into the order you like. Right-click one for a picture of your own, or to
save it as a file (a CSV of YouTube IDs, titles and artists) for another computer or a friend.

**Your listening** counts what you listened to for at least 30 seconds, or half of it. It is kept only on your computer
(`history.jsonl`) and can be switched off or emptied. **Share** makes a picture of it.

**Deleting songs** (`Delete`) moves the file into a backup for 3 days before it is gone for good. Adding the song again
before then brings it back without downloading it.

**A backup** of everything but the songs is one click in **Settings › Library**: settings, playlists, likes, play counts,
your pictures and lyrics, and your listening. The same file moves it all to another computer.

**Closing the window** quits the player, unless **Settings › Layout › Closing the window** says **Keeps playing**. It comes
back from the tray icon, or by starting the player again.

**Discord.** To show what you listen to on your profile, make an application at
[discord.com/developers](https://discord.com/developers/applications), named as friends should read it, and paste its
Application ID in **Settings › Discord & about**. If you run YoutubeMusicDiscordBot on the same computer, playlists can be
sent to its queue, and its queue brought back as a playlist: right-click a playlist, or use the **⋯** next to **Playlists**.

## Keyboard shortcuts

Every one of them can be changed: press `?`, click an action, and press the new key.

| Key | Action | | Key | Action |
|---|---|---|---|---|
| `Space` | play / pause | | `k` | lyrics |
| `n` / `p` | next / previous | | `g` / `j` | translation / pronunciation |
| `→` / `←` | forward / back | | `[` / `]` | lyrics sooner / later |
| `+` / `-` / `m` | louder / quieter / mute | | `u` | up next |
| `s` / `r` | shuffle / repeat | | `v` | song ⇄ video |
| `t` | Now Playing | | `b` | visualiser |
| `i` | mini player | | `o` | output, equaliser, sleep timer |
| `F11` | full screen | | `l` | like |
| `/` or `Ctrl+F` | search | | `y` | add music from YouTube |
| `↑` / `↓`, `Enter` | choose, play | | `c` / `a` | new playlist / add to one |
| `Ctrl+A` | choose all | | `e` | edit details |
| `Delete` | delete songs (3-day backup) | | `F5` | look for new songs |
| `Alt+←` / `Alt+→` | page back / forward | | `Ctrl+B` | sidebar |
| `Ctrl+1` / `Ctrl+2` | Home / Songs | | `Ctrl+,` | settings |
| `?` | all shortcuts | | `Ctrl+Q` | quit |

Mouse: double-click plays (or one click, if you set it so), right-click opens a menu, `Ctrl` and `Shift` choose several, and
nearly everything can be dragged.

## On your phone

<p align="center"><img src="docs/screenshots/phone.jpg" width="720" alt="The player on a phone: Home, the lyrics with furigana and a translation, and the library"></p>

The phone app is a page that your own computer serves, so there is nothing to install from a store: it works on iPhones
and Android phones, and looks and behaves like an app once it is on the home screen.

1. In **Settings › Phone** switch on **The player as an app on your phone**.
2. Point the phone's camera at the picture and open the link.
3. iPhone: tap **Share**, then **Add to Home Screen**. Android: **Add to Home screen** in the browser's menu.

The computer and the phone have to find each other. **[Tailscale](https://tailscale.com)** (free, on both, with the same
account) works at home and on the road, and is encrypted. Without it, turn on **In the home network too**; the music then
goes through your Wi-Fi unencrypted, so do that only at home. (Windows' firewall asks once whether the player may.)

It has your library with search, playlists, mixes, lyrics with readings and translations, YouTube, and the lock screen's
buttons. **Play on your computer** turns the phone into a remote control. **Keep on this phone** saves songs for when the
computer is off or far away. To open the app itself without a connection too, it has to come over https: with Tailscale,
run `tailscale serve --bg 8337` once (on Linux with `sudo`).

The player listens only at your Tailscale address and, if you turn that on, in your home network, never where the whole
internet can reach it. Nobody gets in without the player's secret key, which is in the link and the picture, or the 6-digit
code next to it (five tries, ten minutes).

## Terminal client

![The terminal client: library, songs, and synced lyrics with furigana; album art in the player bar](docs/screenshots/terminal.png)

`vrmusic` opens the same library in the terminal, with nearly everything the window has; both may be open at the same
time. It works in any terminal with 24-bit colour, including SSH apps on phones, and adapts to the size of the screen:

- **Wide terminals** show the library, the song list and the lyrics side by side, with the album art and the visualiser
  below. With `v`, the song's video plays in place of the album art.
- **Narrow ones** (a phone held upright) show one pane at a time: switch with `Tab` or tap the tabs at the top.
- **`t`** switches to a now-playing view with big album art and the lyrics.

| Key | Action | | Key | Action |
|---|---|---|---|---|
| `Space` | play / pause | | `k` / `K` | lyrics / choose others, or paste some |
| `n` / `p` | next / previous | | `j` / `g` | pronunciation / translation |
| `←` / `→` | seek (`Shift`: 30 s) | | `G` | furigana, or pinyin above the line |
| `+` / `-` | volume | | `[` / `]`, `0` | lyrics earlier / later, reset |
| `s` / `r` | shuffle / repeat | | `S` | the selected line is being sung now |
| `Enter` | play / open | | `c` / `a` / `d` | new playlist / add / remove song |
| `Esc` | back, clear search | | `R` / `D` | rename / delete playlist |
| `/` | search | | `Shift+↑` / `↓` | move a playlist, or a song in one |
| `u` / `U` | add to the queue / play next | | `x` / `i` | save / open a playlist file |
| `M` | songs like this one | | `W` | songs a playlist still waits for |
| `N` | don't play this song | | `b` / `I` | to / from the Discord bot |
| `A` | all releases of the artist | | `y` | YouTube: play or add |
| `H` | your listening | | `e` / `X` | edit tags / delete |
| `z` | sleep timer | | `o` / `O` | play through the phone / phone app |
| `v` / `B` | video / visualiser | | `,` | settings |
| `Tab`, `1` `2` `3` | switch pane | | `F5` | look for new songs |
| `t` / `l` | now playing / like | | `?` | all keys |

Click or tap to select, double-click to play, scroll, click the progress bar or a lyric line to jump there. Messages the
player would print go to `~/.cache/lavanda/tui.log`.

**Through the phone.** With `o` the music plays in your phone's browser while the terminal stays in control, and `o`
brings it back at the same second. That is handy over SSH: `vrmusic` runs the player inside tmux where that is installed, so
it keeps going when the SSH app is suspended. Without Tailscale, forward a port
(`ssh -L 8337:127.0.0.1:8337 you@your-computer`) and open `http://localhost:8337`. `vrmusic --phone` starts that way.

## Settings file

Everything can be changed in the settings, and shows at once. For those who prefer a file, all of it is in `config.toml`:

| Data | Linux | Windows | macOS |
|---|---|---|---|
| settings (`config.toml`), playlists, likes, play counts, chosen lyrics (`db.json`), what you listened to (`history.jsonl`), the phone's secret key | `~/.config/lavanda` | `%APPDATA%\lavanda` | `~/Library/Application Support/lavanda` |
| dictionaries and fonts for your songs' languages, your own pictures, deleted songs, fetched programs | `~/.local/share/lavanda` | `%LOCALAPPDATA%\lavanda` | `~/Library/Application Support/lavanda` |
| found lyrics, pictures, albums and genres; can be deleted at any time | `~/.cache/lavanda` | `%LOCALAPPDATA%\lavanda\cache` | `~/Library/Caches/lavanda` |

<details>
<summary>All settings</summary>

```toml
music_dir = "~/Music"
volume = 0.8
shuffle = false
shuffle_style = "fair"           # or "random"
repeat = false
carry_on = true                  # with the queue and the second it was closed at
keep_history = true              # for "Your listening"
when_over = "stop"               # or "more": go on with songs that fit
click_plays = false              # one click plays a song
seek_step = 5                    # seconds per ← / →
volume_step = 0.05
language = "auto"                # "auto", "en", "pt_BR", "es" (only a few labels)

# Sound
output = ""                      # "" is the system's usual one
crossfade = 0.0                  # seconds for which two songs overlap, up to 12
loudness = "off"                 # all songs equally loud: "quiet", "normal", "loud"
equalizer = false
equalizer_bands = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]   # dB for 31, 62, 125, 250, 500 Hz, 1, 2, 4, 8, 16 kHz
speed = 1.0

# Colours
theme_mode = "auto"              # "auto" follows Omarchy, "manual" uses theme_preset
theme_preset = "midnight"        # midnight, graphite, black, ocean, lavender, vampire, cotton candy,
                                 # catppuccin mocha, tokyo night, nord, gruvbox, everforest, rose pine,
                                 # daylight, latte, rose pine dawn, or "own" with the four below
own_base = ""
own_panels = ""
own_text = ""
own_accent = ""
accent = "theme"                 # "theme", "cover" (follows the playing song) or a colour like "#ff4e6a"
background_kind = "none"         # "none", "color", "gradient", "image", "album" (blurred cover)
background_color = "#11111b"
background_gradient_from = "#1e1b2e"
background_gradient_to = "#0f0e17"
background_gradient_angle = 135.0
background_image = ""
background_dim = 0.0             # how dark the picture is made
background_moves = false         # the cover's colours drift slowly on Now Playing
use_glassmorphism = true         # see-through panels
corner_radius = 10.0

# Layout
ui_font = "Inter"
ui_scale = 1.0                   # size of everything
density = "comfortable"          # or "compact"
animations = true
sidebar = "full"                 # "full", "icons" or "hidden"
sidebar_items = ["home", "songs", "artists", "albums", "genres", "liked", "recent", "most_played", "listening"]
player_position = "bottom"       # or "top"
bar_buttons = ["video", "lyrics", "queue", "sound", "mini"]
progress_style = "center"        # or "edge": along the edge of the player bar
panel_side = "right"             # side of the lyrics: "right" or "left"
start_page = "home"              # "home", "songs", "liked" or "last"
home_sections = ["recent", "most_played", "liked", "artists", "albums"]
mixes = true                     # "Made for you" on Home
discover = true                  # "New for you" on Home
greeting = ""                    # instead of "Good evening"
card_size = 150.0
cover_size = 240.0               # on the Now Playing page
cover_shape = "corners"          # "circle", or "record", which turns
show_visualizer = true
visualizer_in_bar = false
spectrum_style = "mirrored"      # "mirrored", "bottom", "dots" or "line"
spectrum_colors = "accent"       # or "rainbow"
clean_titles = true              # "Song" by "Artist" instead of a YouTube title and channel name
mini_on_top = true               # the mini player stays above other windows
close_hides = false              # closing the window leaves the music on
notifications = true             # tell me when a song starts
updates = true                   # tell me about new versions
look_up = true                   # look up albums, genres and artists' pictures online

# Lyrics
lyrics_online = true             # look lyrics up online; false = local files only
lyrics_size = 22.0
lyrics_font = ""
lyrics_weight = "bold"           # "bold", "medium" or "normal"
lyrics_color = ""
lyrics_align = "left"            # or "center"
lyrics_furigana = true
lyrics_pinyin_above = false
lyrics_pronunciation = false
lyrics_translation = false
translate_to = "auto"            # "auto" (your system's language) or a code such as "en"

# Video
video_quality = 0                # 0 = fits the window, or 480, 720, 1080, …
video_hardware = false           # decode on the graphics card
video_delay_ms = 0               # hold the picture back, for Bluetooth headphones

# YouTube (yt-dlp)
yt_dlp_path = "yt-dlp"
yt_dlp_format = "m4a"            # YouTube's own sound, unconverted; or "mp3", "opus", "flac"…
yt_dlp_quality = "128K"          # for mp3
yt_dlp_output = "%(title)s.%(ext)s"
yt_search_results = 15

# Phone
phone = false
phone_wifi = false               # in the home network too, not only through Tailscale
phone_port = 8337

# Discord
discord = false
discord_app = ""                 # the ID of your application
bot_data_dir = "~/src/YoutubeMusicDiscordBot/data"

# Keys that you changed, such as next = "ctrl+right"
[shortcuts]
```

</details>

## Desktop integration

Media keys, the lock screen and the system's media controls work on all three systems (for the terminal player only on
Linux). On Linux that is **MPRIS2**, so `playerctl`, Waybar and desktop widgets do too, and with your Omarchy theme the
player changes its colours along with everything else.

<details>
<summary>Waybar and Hyprland</summary>

```jsonc
"mpris": {
    "format": "{player_icon}  {title} — {artist}",
    "player-icons": { "lavanda": "󰝚", "default": "󰝚" },
    "on-click": "playerctl -p lavanda play-pause",
    "on-scroll-up": "playerctl -p lavanda next",
    "on-scroll-down": "playerctl -p lavanda previous"
}
```

```ini
bind = , XF86AudioPlay, exec, playerctl -p lavanda play-pause
bind = , XF86AudioNext, exec, playerctl -p lavanda next
bind = , XF86AudioPrev, exec, playerctl -p lavanda previous
```

</details>

**Tray icon** (Linux and Windows). Left click shows the window, right click opens the menu; on Linux, middle click plays or
pauses and scrolling skips songs.

## Privacy

There is no account, no advertising and no tracking, and the player works fully offline. It only goes online for these:

| What | Sends | To |
|---|---|---|
| Finding lyrics (switch: **Look for lyrics online**) | the song's title, artist and length, or what you search for | lrclib.net |
| Captions, when no lyrics are found there | the song's video ID | YouTube, via yt-dlp |
| Albums, genres, covers, and artists' releases (switch: **Look up albums, genres and pictures of artists**) | title and artist of songs without album or genre; artists' names | Apple's music catalogue (itunes.apple.com and its picture server) |
| Pictures of artists (the same switch) | the artist's name | YouTube, via yt-dlp and curl |
| “New for you” (switch: **New for you**), songs like one, and going on when the queue is over | the video IDs of songs you play | YouTube, via yt-dlp |
| Playing, adding, searching and videos from YouTube | your search text, the link, or the video | YouTube (or the pasted link's site), via yt-dlp and FFmpeg |
| Thumbnails of results | the video ID | i.ytimg.com |
| Translation, while its switch is on | the lyrics you open | Google Translate |
| Pronunciation of Arabic, Persian, Urdu, Hebrew, Yiddish, Amharic and the languages of India, while its switch is on | the lyrics you open | Google Translate |
| A dictionary or font for a language of your songs; yt-dlp, FFmpeg and Deno, when you agree | nothing but the request | GitHub, PyPI, ffmpeg.martin-riedl.de |
| Whether there is a new version, once a day (switch: **Tell me about new versions**) | nothing but the request | GitHub |
| Your Discord status (off until you switch it on) | the playing song, with a link to its video | the Discord app on your computer |
| “Search cover online” (only when you click it) | the album's artist and title | Google Images, in your browser |

What you listened to, your playlists and your likes never leave your computer, except to your own phone.

## Known limitations

- The interface is in English.
- Lyrics can contain words that are written one way and sung another; furigana show the dictionary reading.
- Translations are made by a machine, line by line: good for the gist, not for the poetry. Google may refuse them for a while
  after very many requests.
- Songs that aren't in Apple's music catalogue get no album by themselves. It answers about 20 questions a minute, so a
  large library fills up over minutes to hours.
- There is no pronunciation line for Thai, Khmer, Lao and Burmese.
- Speed changes the pitch along with it, as with a record.
- After very many requests, or through a VPN, YouTube may refuse a computer for some hours. The player says so; what is in
  your library goes on playing.
- On Linux under Wayland only KDE Plasma lets the mini player stay above other windows, and a hidden window come back from
  the tray icon.
- On a Mac whose headphones are a microphone too, macOS may ask whether the terminal may use the microphone. The player
  never listens: choose **Don't Allow**, and the music plays all the same.
- “Your listening” begins with version 3.0; earlier versions only counted plays.
- iPhones don't let web pages change the volume: use the buttons. Phones don't start sound on their own, so the first song
  needs a tap.

## Building it yourself

You need Rust **1.89 or newer** ([rustup](https://rustup.rs), if your distribution's is older) and, on Linux, a C toolchain, `pkg-config` and ALSA's
headers:

| | |
|---|---|
| Arch | `sudo pacman -S --needed base-devel git rust alsa-lib` |
| Debian, Ubuntu | `sudo apt install build-essential git pkg-config libasound2-dev` |
| Fedora | `sudo dnf install gcc make git pkgconf-pkg-config alsa-lib-devel` |

```bash
git clone https://github.com/CodingTort/vr_hv1-music-player.git
cd vr_hv1-music-player
make install          # Linux: builds both programs and installs them to ~/.local
cargo build --release # Windows and macOS: they are in target/release
```

`make install` puts `lavanda`, `vrmusic-tui` and `vrmusic` in `~/.local/bin` (which has to be on your `PATH`), with an entry in the app
launcher. For all users: `make && sudo make install-files PREFIX=/usr/local`. `make uninstall`, with the same `PREFIX`, removes
it. `packaging/` has the scripts for the files on the releases page.

Useful besides, all optional: `yt-dlp`, `ffmpeg` and `deno` (the player fetches them otherwise), `noto-fonts-cjk` for Chinese,
Japanese and Korean titles, an XDG desktop portal for file dialogs, `libnotify`, `tmux`, and on Linux `pactl` and `pw-dump`, with
which lyrics and videos keep time with slow outputs such as Bluetooth headphones.

<details>
<summary>Project layout</summary>

```
src/
├── main.rs, app.rs         application state, messages, window
├── queue.rs, history.rs, mixes.rs    what plays next, what was listened to, mixes made of it
├── lyrics.rs, japanese.rs, lang.rs   finding lyrics; readings, languages, translation
├── search.rs               search that forgives
├── youtube.rs, stream.rs, tools.rs   yt-dlp: adding songs, playing them at once; fetching the programs
├── catalog.rs, releases.rs, pictures.rs   albums, genres, releases and pictures
├── playlist_io.rs, bot_exchange.rs   playlists of other players, the Discord bot's queue
├── video.rs, clock.rs      music videos in step with the sound
├── discord.rs, update.rs, once.rs    Discord status, new versions, one player at a time
├── config.rs, defaults.rs, looks.rs, state.rs, persist.rs, backup.rs, deleted.rs
├── system.rs               what differs between Linux, Windows and macOS
├── audio/                  decoding, mixing, effects, output, media keys, spectrum
├── library/                library scanner, track model
├── phone/                  the web server and the app for phones
├── tray/                   system tray icon
├── tui/                    the terminal client (a second program sharing the modules above)
└── ui/                     colours, icons, keys, pages, dialogs, menus, widgets
assets/                     icon (Tux), desktop entry, and the fonts built into the app
packaging/                  installers and packages
vendor/iced_winit/          the window library, with one fix for window sizes on Wayland
```

</details>

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in
the [changelog](CHANGELOG.md).

## Credits

- Based on [**lavanda**](https://github.com/sheep-farm/lavanda) by Flavio de Vasconcellos (MIT).
- Icon: [**Tux**](https://commons.wikimedia.org/wiki/File:Tux.svg) by Larry Ewing (lewing@isc.tamu.edu), created with The GIMP.
- Lyrics from [**LRCLIB**](https://lrclib.net), a free and open lyrics database. Albums, genres, covers and releases from
  Apple's [**iTunes Search API**](https://developer.apple.com/library/archive/documentation/AudioVideo/Conceptual/iTuneSearchAPI/index.html).
- Japanese readings with [**MeCab**](https://taku910.github.io/mecab/)'s IPAdic dictionary; Chinese ones
  from [**phrase-pinyin-data**](https://github.com/mozillazg/phrase-pinyin-data) and [**pinyin-data**](https://github.com/mozillazg/pinyin-data) (MIT) and [**OpenCC**](https://github.com/BYVoid/OpenCC) (Apache 2.0).
- Downloads and videos by [**yt-dlp**](https://github.com/yt-dlp/yt-dlp), [**FFmpeg**](https://ffmpeg.org) and [**Deno**](https://deno.com).
- Font: [**Inter**](https://rsms.me/inter/) by Rasmus Andersson (SIL Open Font License). Icons:
  [**Material Symbols**](https://fonts.google.com/icons) by Google (Apache 2.0). Fonts for other scripts: [**Noto**](https://fonts.google.com/noto) (SIL Open Font License).
- The video picture above shows [**Big Buck Bunny**](https://peach.blender.org), © Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
- Built with [iced](https://iced.rs), [ratatui](https://ratatui.rs), [Symphonia](https://github.com/pdeljanov/Symphonia), [cpal](https://github.com/RustAudio/cpal), [lofty](https://github.com/Serial-ATA/lofty-rs), [souvlaki](https://github.com/Sinono3/souvlaki) and [zbus](https://github.com/dbus2/zbus).

Please only download music you have the right to download.

## License

[MIT](LICENSE). Copyright © 2026 CodingTort, and © 2026 Flavio de Vasconcellos for the original lavanda code.

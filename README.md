<div align="center">

<img src="assets/tux.png" width="96" alt="">

# vr_hv1's music player

**A fast, native Linux music player with synced lyrics in every language, music videos and YouTube downloads,**
**on your desktop, in a terminal, and on your phone.** It shows up on your desktop as *vr_hv1's Music Player*.

[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)
[![Platform: Linux](https://img.shields.io/badge/platform-Linux-blue.svg)](#requirements)
[![Wayland & X11](https://img.shields.io/badge/Wayland%20%26%20X11-native-cyan.svg)](#requirements)

![Main window: the Home page, and synced lyrics with furigana, romaji and a translation](docs/screenshots/main.jpg)

</div>

An enhanced fork of [lavanda](https://github.com/sheep-farm/lavanda), built for people who want more
control over how their player looks, who keep their music as local files, and who listen to a lot of
Japanese music.

## Contents

- [Highlights](#highlights)
- [Quick start (Arch Linux)](#quick-start-arch-linux)
- [Requirements](#requirements)
- [Installation](#installation)
- [Using it](#using-it)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Terminal client](#terminal-client)
- [Listen on your phone](#listen-on-your-phone)
- [Configuration](#configuration)
- [Desktop integration](#desktop-integration)
- [Privacy](#privacy)
- [Known limitations](#known-limitations)
- [Project layout](#project-layout)
- [Contributing](#contributing)
- [Credits](#credits)
- [License](#license)

## Highlights

**Lyrics, in any language**
- **Synced lyrics**: the line being sung lights up and the text glides along with the song. Click a line to
  jump there, or scroll to look around: it follows the song again 10 seconds after you stop.
- **How it's pronounced, and what it means**: under each line, a switch each for the pronunciation in Latin
  letters and for a translation into [more than 100 languages](#using-it).
- **Japanese**: furigana above the kanji (spaced so they never overlap) and romaji, from MeCab's
  grammar-aware readings plus corrections for the words that songs use differently. Particles are written
  as sung (は *wa*, へ *e*, を *o*) and endings stay on their verb (愛してる *aishiteru*).
- **Chinese**: pinyin with tone marks, read by the phrase (音樂 is *yīn yuè*, 快樂 *kuài lè*), in traditional
  and simplified characters, under or over the line.
- **Korean** is romanised by rule, with the sound changes between syllables. Russian, Ukrainian, Greek,
  Arabic, Hebrew, Hindi, Tamil and others get a pronunciation line too, and right-to-left lyrics run from
  the right.
- **Only what your songs need is downloaded**: a reading dictionary or a font arrives with the first song in
  that language, and can be removed again in the settings.
- Lyrics come from a `.lrc` file next to the song, the file's embedded lyrics, [LRCLIB](https://lrclib.net),
  or the captions of the song's video. Lookups understand YouTube-style titles
  (`【Artist】Song (Official Video)`, `Artist (아티스트) ‘Song’ Official MV`, `Artist『Song』…`) and covers.
- **Per-song timing fix**: if lyrics run early or late, right-click the line being sung, or nudge with `[` / `]`.

**Song or video**
- **Switch between the song and its music video** (`v`) without a gap: the sound stays your own file, and
  only the picture is streamed, in step with it. Nothing is saved to disk.
- **Choose the quality**, from 144p up to what the video has (1080p60, 1440p, 4K), or leave it on Auto, which
  fits the window. Full screen with `F11`.
- In the terminal client, the video plays in the terminal.

![The video page with its quality menu](docs/screenshots/video.jpg)

**Look and feel**
- A Home page with what you listened to, artists with the picture they chose for their own channel, albums with
  their real covers, a queue, and a Now Playing page with a big cover, the lyrics and a visualiser that moves with
  what you hear.
- **Make it yours**, live, without restarting: 16 themes (3 of them light) or your [Omarchy](https://omarchy.org)
  theme, any accent colour or the cover's own, a background from the playing cover, a picture, a colour or a
  gradient, see-through panels, round or square corners, font, size of everything, compact lists, the sidebar
  as icons or hidden, the player bar on top or at the bottom, the lyrics left or right, and which rows the
  Home page has. Everything glides to its new place, and each group of settings can **go back to its default**.
- **Light**: 1–2% of one processor core while playing, 5% with the visualiser and lyrics running, and about
  205 MB of memory (measured on a recent laptop).

![Four looks: light, icons only with a gradient, compact with the player on top, and the Now Playing page](docs/screenshots/looks.jpg)

**Library and downloads**
- **YouTube search and download** (`y`) through yt-dlp, with a large cover preview and automatic retries.
- **Import from a link**: paste a link to a song, a playlist or an album (YouTube, YouTube Music or any
  site yt-dlp supports) and download one song, or all of them into a new playlist.
- **Playlist files**: export a playlist as a tiny CSV of YouTube IDs and import it on another machine.
  Songs you already have are linked, and missing ones are downloaded.
- **Discord bot playlists**: send a playlist to YoutubeMusicDiscordBot's queue and bring the bot's queue back
  as a playlist, through the bot's `data/playlist_cache.json`.
- Plays MP3, FLAC, OGG, Opus, WAV, AAC, M4A, AIFF and more. Browse by artist, album or genre.
- **Albums and genres, also for songs from YouTube**, which come without them: they are looked up in Apple's public
  music catalogue. What you type in yourself counts more, and albums and genres that you don't want can be deleted.
- Liked songs, play counts, Recently Played and Most Played lists, multi-select and a tag editor.
- **Deleting songs** (`Delete` or right-click → **Delete…**; `X` in the terminal client) moves the
  file and its `.lrc` into a 3-day backup dump (`~/.local/share/lavanda/deleted/`) instead of erasing it.
  After 3 days it is removed for good. Adding the song back before then — from YouTube search, a link
  or a playlist import — restores it from the dump instead of downloading it again.

**Desktop**
- **System tray icon** with play/pause, next, previous and a song tooltip.
- **MPRIS2**: works with `playerctl`, Waybar, media keys and desktop widgets.
- Desktop notifications when the track changes.

**Terminal and phone**
- **Terminal client** (`vrmusic`) with the same library, lyrics, pronunciation, translation, videos, YouTube
  and playlists, album art drawn in the terminal, and mouse/touch support. It fits a phone screen over SSH.
- **Listen on your phone**: press `o` and the music plays in your phone's browser (lock-screen controls,
  synced lyrics), reached privately over Tailscale or an SSH tunnel.

## Quick start (Arch Linux)

```bash
# Build tools, runtime and fonts (already use rustup? leave out `rust`)
sudo pacman -S --needed base-devel git rust alsa-lib yt-dlp ffmpeg curl kakasi icu \
    noto-fonts-cjk libnotify xdg-desktop-portal-gtk

# Better Japanese readings (optional, from the AUR)
yay -S mecab-git mecab-ipadic

# Build and install for your user (to ~/.local)
git clone https://github.com/CodingTort/vr_hv1-music-player.git
cd vr_hv1-music-player
make install
```

Then make sure `~/.local/bin` is on your `PATH`, and launch **vr_hv1's Music Player** from your app launcher
or run `lavanda`. Your music is read from `~/Music`.
In a terminal (or over SSH), run `vrmusic`.

## Requirements

### To build

| Dependency | Why | Arch | Debian / Ubuntu | Fedora |
|---|---|---|---|---|
| Rust **1.89 or newer** | compiler | `rust` (or `rustup`) | use [rustup](https://rustup.rs): distro packages are too old | `rust cargo` |
| C toolchain and `make` | linking, `make install` | `base-devel` | `build-essential` | `gcc make` |
| `pkg-config` | finds ALSA | `pkgconf` (in `base-devel`) | `pkg-config` | `pkgconf-pkg-config` |
| ALSA headers | audio output | `alsa-lib` | `libasound2-dev` | `alsa-lib-devel` |

### To run

These are already present on any normal Linux desktop:

- A **Wayland** compositor (tested on Hyprland) or an **X11** session
- Working **GPU drivers** (Vulkan or OpenGL, e.g. Mesa)
- **PipeWire**, PulseAudio or plain ALSA for sound
- A **D-Bus** session bus (for MPRIS and the tray icon)

### Optional features

Everything below is optional. When a tool is missing, the app keeps working without that one feature
(and tells you what to install).

| Feature | Needs | Arch | Debian / Ubuntu | Fedora |
|---|---|---|---|---|
| YouTube search and download, videos, artists' pictures | `yt-dlp`, `ffmpeg` | `yt-dlp ffmpeg` | `yt-dlp ffmpeg` (or yt-dlp's [official release](https://github.com/yt-dlp/yt-dlp#installation), which stays current) | `yt-dlp ffmpeg` (RPM Fusion) |
| Online lyrics, translation, thumbnails, language downloads, albums and genres | `curl` | `curl` | `curl` | `curl` |
| Romaji and furigana | `kakasi` | `kakasi` | `kakasi` | `kakasi` |
| Pronunciation of Russian, Ukrainian, Greek and similar | `icu` (`uconv`) | `icu` | `icu-devtools` | `libicu` (provides `uconv`) |
| Accurate Japanese readings (recommended alongside kakasi) | `mecab` with the IPAdic dictionary | AUR: `mecab-git mecab-ipadic` | `mecab mecab-ipadic-utf8` | `mecab mecab-ipadic` |
| Lyrics, videos and the visualiser in time with slow outputs, such as Bluetooth | `pactl`, `pw-dump` (PipeWire) | `libpulse pipewire` | `pulseaudio-utils pipewire-bin` | `pulseaudio-utils pipewire-utils` |
| Track-change notifications | `notify-send` | `libnotify` | `libnotify-bin` | `libnotify` |
| File dialogs (background picture, playlist import/export) | an XDG desktop portal | `xdg-desktop-portal-gtk` (or `-hyprland`, `-kde`) | `xdg-desktop-portal-gtk` | `xdg-desktop-portal-gtk` |
| Tray icon | a StatusNotifierItem tray (Waybar `tray`, KDE, GNOME with AppIndicator) | — | — | — |
| "Show window" from the tray | Hyprland (`hyprctl`) | — | — | — |
| Live theme following | [Omarchy](https://omarchy.org) | — | — | — |
| Command-line control | `playerctl` | `playerctl` | `playerctl` | `playerctl` |
| [Listening on your phone](#listen-on-your-phone) without an SSH tunnel | [Tailscale](https://tailscale.com) on the computer and the phone | `tailscale` | [tailscale.com/download](https://tailscale.com/download) | `tailscale` |
| Keeping the terminal client running when SSH disconnects (`vrmusic` uses it when installed) | `tmux` | `tmux` | `tmux` | `tmux` |
| Phone playback of OGG, Opus and other formats Safari can't play | `ffmpeg` | `ffmpeg` | `ffmpeg` | `ffmpeg` (RPM Fusion) |

### Fonts

Nothing to install: the desktop app brings its own font ([Inter](https://rsms.me/inter/)) and icons, and any
other font can be chosen in the settings. Lyrics and titles in other scripts use your system's fonts. For a
language that none of them can show, the app downloads the matching Noto font once a song needs it. If you
listen to Chinese, Japanese or Korean music, `noto-fonts-cjk` (Debian: `fonts-noto-cjk`, Fedora:
`google-noto-sans-cjk-fonts`) is worth having, and it also helps your terminal.

## Installation

```bash
git clone https://github.com/CodingTort/vr_hv1-music-player.git
cd vr_hv1-music-player
make install          # builds in release mode, installs to ~/.local
```

The first build takes about 2 minutes on a recent 8-core or larger machine (longer on fewer cores);
rebuilding after changing the code takes under half a minute.

`make install` puts these files in place:

| File | Location |
|---|---|
| desktop app | `~/.local/bin/lavanda` |
| terminal client, and `vrmusic`, which runs it in tmux | `~/.local/bin/vrmusic-tui`, `~/.local/bin/vrmusic` |
| app launcher entry | `~/.local/share/applications/lavanda.desktop` |
| icon | `~/.local/share/icons/hicolor/{scalable,256x256}/apps/tort-music-player.*` |

To install system-wide instead, build as yourself, then copy the files as root:
`make && sudo make install-files PREFIX=/usr/local`. To remove it again, run `make uninstall` with the
same `PREFIX` (and `sudo` for a system-wide install).

Other useful targets: `make` (build only), `make test` (run the test suite), `make run`.

> The program is called `lavanda` because its settings and library data live in `~/.config/lavanda`,
> shared with the original project. If you are coming from lavanda, your library, playlists and settings
> carry over.

## Using it

**Your library.** Put music in `~/Music` (or set `music_dir`). It is scanned at start-up; press `F5` after
adding files. Browse by Artists, Albums or Genres in the sidebar. A song's cover comes from the file's embedded art,
or from `cover.jpg` / `folder.jpg` next to it.

**Albums and genres.** Songs from YouTube, and others whose file names no album or genre, are looked up in Apple's
music catalogue. Your files don't change. If something is wrong, right-click the song and choose **Edit details**
(`e`): what you type in stays, also if you empty a field. To delete an album or genre, right-click it and choose
**Delete…** (`X` in the terminal client). Its songs stay in your library; for an album, a second button deletes them
too, with the 3-day backup. **Settings › Library & playback** brings deleted albums and genres back, and has the
switch that turns the look-up off.

**Artists' pictures** are those of their YouTube channels; an artist without one is shown with a song's cover. If a
picture is somebody else's, or you prefer a cover, right-click the artist and choose **Show a song's cover instead**.

**Lyrics.** Press `k` or click the lyrics button. To use your own lyrics, save a `.lrc` file with
the same name as the song next to it. If the lyrics are early or late, right-click the line that is being
sung right now; the offset is saved for that song.

**Pronunciation and translation.** The switches under the lyrics show what the song's language offers:
**Translation** (`g`), **Romaji** / **Pinyin** / **Romaja** / **Pronunciation** (`j`), and **Furigana** or
**Pinyin above** for readings over the characters. The language to translate to is your system's unless you
pick another in **Settings › Lyrics & languages**, where you also find the text size, the alignment, and what was
downloaded for each language. Install MeCab for the most accurate Japanese readings: without it, kakasi is
used, which sometimes misreads conjugated verbs and set phrases.

![The Now Playing page: a song with furigana, romaji and an English translation](docs/screenshots/now-playing.jpg)

**Videos.** Press `v`, or switch between **Song** and **Video** on the Now Playing page. The quality menu is at
the top right; on **Auto** the picture fits the size it is shown in. Songs downloaded from YouTube know their
video; for other files there is none. The picture waits for the sound as long as PipeWire says your output takes. If
it still runs ahead, as with some Bluetooth headphones, hold it back in **Settings › Video**.

**Settings.** Changes show at once. Each group has a **Revert to default**, and pages with several groups one for the
whole page; **Undo** is there until you change something else or leave the page. In the terminal client's settings,
`r` reverts the selected line. Your music folder is never changed by it.

**Queue.** `u` shows what plays next: click a song to jump to it, or take it out with ×. Right-click a song
anywhere for **Play next** and **Add to queue**.

**YouTube.** Press `y`, type a search and press Enter. Pick a result with `↑` / `↓` or a click to see its
cover, then press Enter or **Download** to download it into your library.
Files are tagged automatically, including the video ID, which playlist files rely on.

**Links.** Paste a link into the same box instead of a search: a song, a playlist or an album (from
YouTube, YouTube Music, or any site yt-dlp supports), then press Enter. A playlist or album lists all its
songs: download one, or click **Download all into a playlist** (`A` in the terminal client) to download
the songs you don't have yet into a new playlist named after it, in the same order. The playlist is
filled in when the last download finishes.

**Playlist files.** Right-click a playlist and choose **Save as a file…** to get a `.csv`. The **⋯** button next
to **Playlists** loads one: matching songs are linked, and missing ones are downloaded from YouTube one by one.
The format is `youtube_id,title,artist`, one song per line.

**Discord bot.** If you run YoutubeMusicDiscordBot on the same machine, point `bot_data_dir` at its `data/`
folder (default `~/src/YoutubeMusicDiscordBot/data`; also under **Settings › Discord bot & about**). Right-click a
playlist and choose **Send to the Discord bot** (`b` in the terminal client) to replace the bot's saved queue
with that playlist's songs, matched by YouTube id (local files without one are skipped). The **⋯** button next to
**Playlists** (`I` in the terminal client) brings the bot's saved queue back as a new playlist, downloading songs
you don't have yet. The bot reads the queue file when it starts.

## Keyboard shortcuts

| Key | Action | | Key | Action |
|---|---|---|---|---|
| `Space` | play / pause | | `k` | lyrics |
| `n` / `p` | next / previous | | `g` | translation |
| `→` / `←` | seek | | `j` | pronunciation |
| `+` / `-` / `m` | volume / mute | | `[` / `]` | lyrics 0.5 s earlier / later |
| `s` / `r` | shuffle / repeat | | `u` | up next |
| `t` | Now Playing page | | `v` | song ⇄ video |
| `F11` | full screen | | `b` | visualiser |
| `↑` / `↓`, `Enter` | move, play | | `y` | add music from YouTube |
| `Ctrl+F` or `/` | search | | `l` | like |
| `Ctrl+A` | select all | | `c` / `a` | new playlist / add to playlist |
| `Delete` | delete selected song(s) (3-day backup) | | `e` | edit tags |
| `Alt+←` / `Alt+→` | page back / forward | | `F5` | rescan library |
| `Ctrl+,` | settings | | `?` | all shortcuts |

Mouse: double-click a track to play it, right-click for context menus, `Ctrl+Click` / `Shift+Click` to
select several.

## Terminal client

![The terminal client: library, songs, and synced lyrics with furigana; album art in the player bar](docs/screenshots/terminal.png)

`vrmusic` opens the same player in the terminal (it has its own page, with downloads and an iPhone guide:
[vr_hv1-music-player-TUI-VERSION](https://github.com/CodingTort/vr_hv1-music-player-TUI-VERSION)): it uses the same library, playlists, likes, lyric
timing fixes and settings as the desktop app (run one of the two at a time). It works in any terminal
with 24-bit colour, including SSH apps on phones, and adapts to the size of the screen:

- **Wide terminals** show the library, the song list and the lyrics side by side, with the album art,
  progress and visualiser below. With `v`, the song's video plays in place of the album art of the now-playing
  view.
- **Narrow ones** (a phone held upright) show one pane at a time: switch with `Tab` or tap the tabs at the top.
- **`t`** switches to a now-playing view with big album art and the lyrics.

| Key | Action | | Key | Action |
|---|---|---|---|---|
| `Space` | play / pause | | `k` | lyrics pane |
| `n` / `p` | next / previous | | `j` / `g` | pronunciation / translation |
| `←` / `→` | seek (`Shift`: 30 s) | | `G` | furigana, or pinyin above the line |
| `+` / `-` | volume | | `[` / `]`, `0` | lyrics earlier / later, reset |
| `s` / `r` | shuffle / repeat this song | | `S` | sync the selected lyric line to now |
| `Enter` | play / open artist, album… | | `c` / `a` / `d` | new playlist / add / remove song |
| `Esc` / `⌫` | back, clear search | | `R` / `D` | rename / delete playlist |
| `X` | delete song (3-day backup dump), album or genre | | | |
| `/` | search | | `x` / `i` | export / import playlist (CSV) |
| `b` / `I` | send playlist to / get queue from Discord bot | | | |
| `Tab`, `1` `2` `3` | switch pane | | `y` | YouTube search and download |
| `t` | now-playing view | | `o` / `O` | play on your phone ⇄ this computer / show the phone code |
| `l` | like | | `e` | edit tags |
| `v` / `B` | song ⇄ video / visualiser | | `,` | settings |
| `F5` | rescan library | | `?` | all keys |

Mouse and touch: click or tap to select, double-click to play, scroll, click the progress bar to seek,
click a lyric line to jump to it. After you scroll the lyrics, they follow the song again 10 seconds later. Messages the player would print go to `~/.cache/lavanda/tui.log`.

## Listen on your phone

<p align="center"><img src="docs/screenshots/phone.png" width="560" alt="On an iPhone: vrmusic in an SSH app (now-playing view with furigana) and the phone player in Safari, playing the same song with synced lyrics"></p>

Press `o` in the terminal client and the music moves to your phone: it plays in the phone's browser
(Safari on an iPhone), with the album art, synced lyrics (kept centred on the line being sung; scroll them
freely, and they return to it 10 seconds after you stop) and lock-screen controls, in the player's theme. The terminal client
stays the remote control, and the page has its own play, pause and skip buttons. Press `o` again to bring
the music back to the computer at the same spot.

The page is served by the terminal client itself. It listens only on the computer itself and on its
Tailscale address, never on your other networks. A phone gets in with a 6-digit code shown in the
terminal (5 tries, 10 minutes), which hands it the player's secret key.

**With Tailscale** (recommended): install Tailscale on the computer and the phone, signed in to the same
account. Press `o`: the terminal shows a short address such as `http://my-laptop:8337` and a 6-digit
code. Open the address in Safari and enter the code (it works for 10 minutes; `O` shows a new one). You
land on the player, whose link now carries the key: tap **Share › Add to Home Screen** to keep it as an app.

**With an SSH tunnel**: connect with a port forward, e.g. `ssh -L 8337:127.0.0.1:8337 you@your-computer`
(in Termius: *Port Forwarding*, local, 8337 → 127.0.0.1:8337), press `o`, open `http://localhost:8337` and
enter the code. On an iPhone the tunnel stops a short while after you switch away from the SSH app, so
Tailscale works better there.

**Over SSH, start it with `vrmusic`**: it runs the player inside tmux, so the player keeps going when the
SSH app on your phone is suspended, and running `vrmusic` again takes you back to it. (`vrmusic-tui` runs
the player directly, without tmux.)

Tips: the first song needs a tap (phones don't start sound on their own). With the phone locked, songs
still move on by themselves and the lock-screen buttons work; commands from the terminal reach the page
when it's back on screen. `vrmusic --phone` starts straight in phone mode.

## Configuration

Settings are written to `~/.config/lavanda/config.toml` on first launch. Most of them can be changed in
the Settings dialog; every option is listed here:

```toml
music_dir = "~/Music"            # your library, scanned at start-up
volume = 0.8
shuffle = false
repeat = false
language = "auto"                # "auto", "en", "pt_BR", "es" (translates only a few labels)
seek_step = 5                    # seconds per ← / →
volume_step = 0.05

# Appearance
theme_mode = "auto"              # "auto" follows Omarchy, "manual" uses theme_preset
theme_preset = "midnight"        # midnight, graphite, black, ocean, lavender, vampire, cotton candy,
                                 # catppuccin mocha, tokyo night, nord, gruvbox, everforest, rose pine,
                                 # and the light ones: daylight, latte, rose pine dawn
accent = "theme"                 # "theme", "cover" (follows the playing song) or a colour like "#ff4e6a"
ui_font = "Inter"
ui_scale = 1.0                   # size of everything
density = "comfortable"          # or "compact"
use_glassmorphism = true         # see-through panels
corner_radius = 10.0
background_kind = "none"         # "none", "color", "gradient", "image", "album" (blurred cover)
background_color = "#11111b"
background_gradient_from = "#1e1b2e"
background_gradient_to = "#0f0e17"
background_gradient_angle = 135.0
background_image = ""

# Layout
sidebar = "full"                 # "full", "icons" or "hidden"
player_position = "bottom"       # or "top"
panel_side = "right"             # side of the lyrics: "right" or "left"
progress_style = "center"        # or "edge": along the edge of the player bar
home_sections = ["recent", "most_played", "liked", "artists", "albums"]
cover_size = 240.0               # on the Now Playing page, 160–640 px
show_visualizer = true
visualizer_in_bar = false        # also behind the player bar's buttons
spectrum_style = "mirrored"      # "mirrored" or "bottom"
clean_titles = true              # "Song" by "Artist" instead of a YouTube title and channel name
look_up = true                   # look up albums, genres and artists' pictures online
notifications = true

# Lyrics
lyrics_online = true             # look lyrics up online; false = local files only
lyrics_size = 22.0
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
yt_dlp_format = "mp3"            # any format yt-dlp's --audio-format accepts
yt_dlp_quality = "128K"
yt_dlp_output = "%(title)s.%(ext)s"
yt_search_results = 15

# Terminal client
phone_port = 8337                # port of the phone player page

# Discord bot (YoutubeMusicDiscordBot) data folder used for playlist exchange
bot_data_dir = "~/src/YoutubeMusicDiscordBot/data"
```

| Data | Where |
|---|---|
| settings | `~/.config/lavanda/config.toml` |
| volume, window and panel sizes | `~/.config/lavanda/state.toml` |
| playlists, likes, play counts, lyric offsets, deleted albums and genres | `~/.config/lavanda/db.json` |
| downloaded lyrics and translations | `~/.cache/lavanda/lyrics/` |
| albums and genres that were looked up; pictures of artists and albums | `~/.cache/lavanda/albums.json`, `~/.cache/lavanda/pictures/` |
| reading dictionaries and fonts for the languages of your songs | `~/.local/share/lavanda/languages/` |
| the phone player's secret key (delete it to make a new one) | `~/.config/lavanda/phone-key` |
| terminal client log; songs converted for the phone | `~/.cache/lavanda/tui.log`, `~/.cache/lavanda/phone/` |

## Desktop integration

**Waybar.** The tray icon appears in Waybar's `tray` module. To show the current song, add an `mpris` module:

```jsonc
"mpris": {
    "format": "{player_icon}  {title} — {artist}",
    "player-icons": { "lavanda": "󰝚", "default": "󰝚" },
    "on-click": "playerctl -p lavanda play-pause",
    "on-scroll-up": "playerctl -p lavanda next",
    "on-scroll-down": "playerctl -p lavanda previous"
}
```

**Global shortcuts (Hyprland).**

```ini
bind = , XF86AudioPlay, exec, playerctl -p lavanda play-pause
bind = , XF86AudioNext, exec, playerctl -p lavanda next
bind = , XF86AudioPrev, exec, playerctl -p lavanda previous
```

**Tray icon.** Left click shows the window, middle click plays or pauses, scrolling skips tracks, and
right click opens the menu.

## Privacy

The player works fully offline. It only goes online for these:

| What | Sends | To |
|---|---|---|
| Lyrics lookup (turn off with `lyrics_online = false`) | the playing song's title, artist and length | lrclib.net |
| Captions, when no lyrics are found there | the song's video ID | YouTube, via yt-dlp |
| Albums, genres and album covers (turn off with `look_up = false`) | the title and artist of songs from YouTube, and of others whose file has no album or genre | Apple's music catalogue (itunes.apple.com and its picture server) |
| Pictures of artists (the same switch) | the artist's name | YouTube, via yt-dlp and curl |
| Translation, while its switch is on | the lyrics you open | Google Translate |
| Pronunciation of Arabic, Persian, Urdu, Hebrew, Yiddish, Amharic and the languages of India, while its switch is on | the lyrics you open | Google Translate |
| Watching a song's video | the video ID | YouTube, via yt-dlp and ffmpeg |
| A dictionary or font for a language in your library | nothing but the request | GitHub |
| YouTube search and download | your search text, the link you pasted, or the video you picked | YouTube (or the pasted link's site), via yt-dlp |
| Search-result thumbnails and cover previews | the video ID | i.ytimg.com |
| "Search cover online" in the tag editor (only when you click it) | the album's artist and title | Google Images, in your browser |

Nothing else leaves your computer. The phone player (terminal client, `o`) serves your music only on the
computer itself and its Tailscale address, and only to links that carry its secret key.

## Known limitations

- The interface is in English. The `language` setting only translates the "No track" and "Unknown"
  placeholders (into Portuguese or Spanish).
- Without MeCab, furigana and romaji come from kakasi, which sometimes misreads conjugated verbs and set
  phrases. Lyrics can also contain words that are written one way and sung another; furigana show the
  dictionary reading.
- Translations are made by a machine, line by line: good for the gist, not for the poetry. Google may refuse
  them for a while after very many requests.
- Videos need an internet connection fast enough for the chosen quality, and only songs from YouTube have one.
- Songs that aren't in Apple's music catalogue get no album by themselves, and only the genre their artist usually
  makes. The catalogue takes about 20 questions a minute, so a large library fills up over minutes to hours.
- There is no pronunciation line for Thai, Khmer, Lao and Burmese.
- The prebuilt release needs glibc 2.44 or newer (current Arch-based systems; 2.43 for the terminal client alone);
  elsewhere, build from source.
- "Show window" from the tray works on Hyprland; on other desktops, use your task bar.
- Seek accuracy depends on the file format, and there is no gapless playback.
- Run the desktop app or the terminal client, not both: they would both play, and only one gets the
  media keys.
- The terminal client's album art and videos need a terminal with 24-bit colour (almost all have it).
- Phone playback is controlled from the page and the terminal; while the phone is locked, commands from
  the terminal wait until the page is on screen again (the lock-screen buttons always work).

## Project layout

```
src/
├── main.rs, app.rs         application state, messages, window
├── lyrics.rs               lyrics lookup, LRC parsing, romaji, furigana (MeCab / kakasi)
├── lang.rs                 telling languages apart, pinyin, other scripts, translation, downloads
├── video.rs, clock.rs      music videos in step with the sound
├── catalog.rs              albums and genres: looked up, typed in or deleted
├── pictures.rs             pictures of artists and albums
├── youtube.rs              yt-dlp search and download
├── playlist_io.rs, bot_exchange.rs   playlist files, the Discord bot's queue
├── deleted.rs              the 3-day backup of deleted songs
├── tray.rs                 system tray icon (StatusNotifierItem + dbusmenu)
├── cover.rs                album covers squared without cropping (shared)
├── config.rs, defaults.rs, state.rs, persist.rs, locale.rs
├── audio/                  decoding and output, spectrum analysis, MPRIS
├── library/                library scanner, track model
└── ui/
    ├── theme.rs, icons.rs  colours and styles, fonts and icons
    ├── glide.rs            the window's layout, and how it glides from one to another
    ├── views/              sidebar, song lists, Home, Now Playing, panel, settings, dialogs, menus
    └── widgets/            lyrics, visualiser, seek bar, video, one-line text, the window's parts
src/tui/                    the terminal client (a second program sharing the modules above)
├── main.rs, app.rs         startup, state and behaviour
├── view.rs, input.rs, art.rs   drawing, keys and mouse, album art in the terminal
└── phone.rs, phone.html    the phone player: small web server and the page
assets/                     icon (Tux), desktop entry, and the fonts built into the app
```

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in
the [changelog](CHANGELOG.md).

## Credits

- Based on [**lavanda**](https://github.com/sheep-farm/lavanda) by Flavio de Vasconcellos (MIT).
- Icon: [**Tux**](https://commons.wikimedia.org/wiki/File:Tux.svg) by Larry Ewing (lewing@isc.tamu.edu), created with The GIMP.
- Lyrics from [**LRCLIB**](https://lrclib.net), a free and open lyrics database. Albums, genres and album covers from
  Apple's [**iTunes Search API**](https://developer.apple.com/library/archive/documentation/AudioVideo/Conceptual/iTuneSearchAPI/index.html).
- Japanese readings by [**MeCab**](https://taku910.github.io/mecab/) and [**KAKASI**](http://kakasi.namazu.org/); Chinese ones
  from [**phrase-pinyin-data**](https://github.com/mozillazg/phrase-pinyin-data) and [**pinyin-data**](https://github.com/mozillazg/pinyin-data) (MIT) and [**OpenCC**](https://github.com/BYVoid/OpenCC) (Apache 2.0).
- Downloads and videos by [**yt-dlp**](https://github.com/yt-dlp/yt-dlp) and [**FFmpeg**](https://ffmpeg.org).
- Font: [**Inter**](https://rsms.me/inter/) by Rasmus Andersson (SIL Open Font License). Icons:
  [**Material Symbols**](https://fonts.google.com/icons) by Google (Apache 2.0). Fonts for other scripts: [**Noto**](https://fonts.google.com/noto) (SIL Open Font License).
- The video picture above shows [**Big Buck Bunny**](https://peach.blender.org), © Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
- Built with [iced](https://iced.rs), [ratatui](https://ratatui.rs), [Symphonia](https://github.com/pdeljanov/Symphonia), [cpal](https://github.com/RustAudio/cpal), [lofty](https://github.com/Serial-ATA/lofty-rs) and [zbus](https://github.com/dbus2/zbus).

Please only download music you have the right to download.

## License

[MIT](LICENSE). Copyright © 2026 CodingTort, and © 2026 Flavio de Vasconcellos for the original lavanda code.

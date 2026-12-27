# Changelog

All notable changes to this project. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [3.0.0] - 2026-12-27

The player for all your devices: Windows and macOS besides Linux, and an app for your phone. And everything that
people miss in the big streaming apps, or wish were different there.

### Added

**On more devices**
- **Windows and macOS**, with an installer or as a folder, media keys, notifications and, on Windows, an icon beside the
  clock. The programs for YouTube are fetched by the player itself, if you agree.
- **Linux packages** for Debian, Ubuntu, Fedora, openSUSE and Arch, an AppImage, all of them also for ARM, and programs
  that run on systems from 2020 on (glibc 2.31) instead of only the newest.
- **An app for your phone** (iPhone and Android), served by your own computer: library, search, playlists, lyrics,
  YouTube, songs kept on the phone, and a remote control for the computer. **Settings › Phone** shows a picture to scan.

**Playing**
- **A fair shuffle**: every song once, artists spread out, and what was heard lately comes later.
- **No gaps** between songs, **crossfade** up to 12 seconds, **the same loudness** for all songs, a 10-band
  **equaliser**, **speed**, a **sleep timer** that fades out, and the choice of the **sound output**.
- It **carries on** with the queue, the song and the second it was closed at. When the queue is over it stops, or goes on
  with songs that fit.
- **“Don't play this”** for songs and artists. **Play songs like this** for a radio from any song.
- **Drag** songs in the queue, in playlists and onto playlists; keep the queue as a playlist.
- **Mini player** (`i`), and closing the window can leave the music on.

**Finding music**
- **Home** has mixes of your own songs, new every day, songs from YouTube that go with them, and **new releases** by your
  artists. An artist's page has **all releases**, by date.
- **Search that forgives** missing accents and apostrophes, typos, romaji and pinyin, and finds words from the lyrics.
- **Songs from YouTube play at once**, without being added first.
- **Playlists from Spotify, Apple Music, YouTube Music, Deezer and others**, and lists such as M3U: songs you have are
  linked, and the others wait in the playlist.
- **Your listening**: figures for the last 7 or 30 days, this year and all time, and a picture of them to share.
- **Songs you have twice** are found, and new files in the music folder are noticed by themselves.

**Lyrics**
- **Other lyrics…**: choose from a list, or paste your own. They are part of your library and of the backup.
- **Share a line as a picture**, copy it, or say that it is being sung right now, with a right click.
- Font, thickness and colour of the lyrics.

**Your player**
- **Ready-made looks**, your own colours, looks to share as a line of text, all **shortcuts** changeable, the order of the
  sidebar, the player bar's buttons and the Home page, more visualisers, a turning record as the cover, moving colours
  behind Now Playing, an own greeting, the page to start with, and the size of covers.
- **Own pictures** for playlists, artists, albums and genres.
- **Artists with the picture of their YouTube channel**, and albums with their real covers.
- **Albums and genres are found by themselves** for songs from YouTube, in Apple's public music catalogue, and can be
  deleted. What you type in yourself always counts more.
- **Revert to default** in the settings, for each group and for a whole page, with **Undo**.
- **A backup** of everything but the songs in one file, also to move to another computer.
- **Discord status** (off until you switch it on), and a note when there is a new version.

### Changed

- **Right-clicking a line of the lyrics opens a menu.** What it did before, telling that the line is being sung now, is in
  there.
- **New users get songs from YouTube as M4A**, which is what YouTube has: nothing is lost by converting, and they
  arrive sooner. Your own setting stays.
- **The window and the terminal client can be open at the same time.** Neither undoes the other's changes.
- A second start brings the player that is already open to the front.
- A song counts as played after 30 seconds, or half of it, instead of at once.
- **kakasi, MeCab and ICU aren't needed any more.** The player reads Japanese itself, with a dictionary it fetches when a
  Japanese song first needs it.
- **Layouts glide** instead of jumping, and the visualiser, the lyrics and videos keep time with the sound that leaves the
  speakers, also with Bluetooth headphones. If you corrected a song's lyrics by hand because of that, check it again.
- The phone page listens in the home network only if you allow it, and never where the whole internet can reach it.

### Fixed

- Lyrics for songs without an artist. For mixes of more than an hour it says that there are none, not that it failed.
- Videos whose link is refused by YouTube are asked for again instead of staying black.
- The buttons at the top of a page have room in a narrow window too.
- `Ctrl+F` and `/` also work on the Now Playing page. After playing a search result, the shortcuts work at once.
- `?` opens the list of shortcuts instead of the search, and the shortcuts work on German, Russian and other keyboards.
- A song list stays where it was when you come back from the Now Playing page.

## [2.0.0] - 2026-12-26

### Added

- **Videos**: switch between a song and its music video (`v`, or **Song | Video** on the Now Playing page)
  without a gap. The sound stays the song's own file; the picture is streamed from YouTube in step with it, and
  nothing is saved. Choose the quality from 144p up to what the video has, or leave it on Auto. Full screen with
  `F11`. In the terminal client, `v` plays the video in the terminal.
- **Lyrics in every language**: each line can show how it is pronounced and what it means underneath (`j` and
  `g`). Translation into 111 languages; pronunciation for Japanese, Chinese, Korean, Russian, Ukrainian,
  Belarusian, Bulgarian, Serbian, Macedonian, Greek, Georgian, Armenian, Arabic, Persian, Urdu, Hebrew, Yiddish,
  Amharic and the languages of India. Right-to-left lyrics run from the right.
- **Chinese pinyin** with tone marks, read by the phrase (音樂 *yīn yuè*, 快樂 *kuài lè*) in traditional and
  simplified characters, under the line or above the characters.
- Reading dictionaries and fonts are **downloaded only for languages that are in your library**, and can be
  removed in the settings.
- Lyrics can also come from the **captions of the song's video**.
- **Home page**, pages for artists, albums and genres, a **queue** (`u`) with **Play next** and **Add to queue**,
  and a Now Playing page.
- **A lot more to customise**, live: accent colour (also from the playing cover), seven new themes, font, size of
  everything, compact lists, the sidebar as icons or hidden, the player bar on top or at the bottom, the side
  of the lyrics, their size and alignment, the progress bar, the Home page's rows.
- **Discord bot playlist exchange** with YoutubeMusicDiscordBot: send a playlist to the bot's queue (right-click a
  playlist; terminal: `b`) and bring the bot's queue back as a playlist (the **⋯** next to **Playlists**; terminal:
  `I`), reading and writing its `data/playlist_cache.json`. Songs are matched by YouTube id; local files without
  one are skipped, and songs missing from the library are downloaded. The bot's data folder is `bot_data_dir`.

### Changed

- **A new look** for the desktop app. Your theme, background, playlists, likes and other settings carry over.
- **Changed keys**: in the desktop app, `v` is the video and `b` the visualiser; new are `m` (mute), `g`
  (translation), `j` (pronunciation) and `u` (up next). In the terminal client, `v` is the video, `B` the
  visualiser, `g` the translation and `G` the furigana.
- The interface font and the icons are **built in**: UDEV Gothic NF and JetBrainsMono Nerd Font aren't needed
  any more.
- **Lighter**: with the visualiser and lyrics showing, 3% of a processor core instead of 5%, and 1–2% with
  just the song list. After playing through 23 songs it uses 165 MB of memory instead of 240 (measured on the
  same laptop).
- **More accurate romaji and furigana**: some 50 words that the dictionary reads differently from how they are
  sung, spaces where people put them (*yume da*, *genki na ko*), quotation marks and brackets in their place,
  words in katakana that belong in hiragana, and small っ kept with its word.
- The order of a song list is remembered.

### Fixed

- **Wrong YouTube link for some songs**: when a song's description contained links to other videos, one of those
  was taken for the song's own. Playlist files exported with 1.4.0 or earlier can therefore contain a wrong
  song: export them again.
- Changing the cover of the playing song shows at once.

## [1.4.0] - 2026-12-21

### Added

- **Korean lyrics**: Korean songs load their Hangul lyrics from LRCLIB, and the script switch (`j` in the
  terminal client, **Romaja** in the lyrics panel) romanises them by rule (Revised Romanization, with
  liaison and nasalization). Chinese lyrics are no longer mistaken for Japanese.
- **Delete songs** (desktop: `Delete` key or right-click → **Delete song…**; terminal: `X`): the audio
  file and its `.lrc` go to a 3-day backup dump (`~/.local/share/lavanda/deleted/`), are removed from the
  library, playlists, favourites and play counts, and are purged automatically after 3 days. Adding the
  song back from YouTube or a playlist import restores it from the dump instead of downloading it again.

### Changed

- **More lyrics found**: YouTube-style titles are cleaned up more thoroughly (artist aliases in brackets,
  `Artist『Title』`, descriptions after a pipe, decorations like `Official MV`, Latin titles in brackets
  for Hangul songs), and several cleaned-up readings are tried in turn.
- **More accurate romaji**: particles は / へ / を are written as sung (*wa* / *e* / *o*) by part of speech,
  こんにちは / こんばんは become *konnichiwa* / *konbanwa*, and auxiliaries (`てる`, `いる`, `しまう`…)
  stay on their verb (愛してる → *aishiteru*). English words like "he" are no longer rewritten.
- **Furigana no longer overlaps**: readings in the desktop lyrics view are shifted apart when they would
  touch a neighbouring reading.

## [1.3.1] - 2026-11-21

### Fixed

- Desktop app: with the cursor in the YouTube dialog's search box, Esc only took the cursor out of the
  box, and a second Esc was needed to close the dialog. In between, typing went nowhere and Enter
  downloaded the selected result. One Esc closes the dialog now.

## [1.3.0] - 2026-11-21

### Added

- **Links in the YouTube dialog** (`y`, desktop app and terminal client): paste a link to a song, a
  playlist or an album (YouTube, YouTube Music, or any site yt-dlp supports) instead of a search. A
  playlist or album lists all its songs: download one, or all of them into a new playlist named after it
  (**Download all into a playlist**, or `A` in the terminal client). Songs you already have are linked
  instead of downloaded again.
- The YouTube dialog shows a large preview of the selected result's cover, with its title, channel and
  length.

### Changed

- The YouTube dialog is bigger, with rounded corners, results and search box. The search box has the
  keyboard focus when the dialog opens.
- **Faster to build**: the release build is optimised for speed instead of size, without whole-program
  optimisation. On a 20-core machine a clean build takes 2 minutes instead of 3, and a rebuild after
  changing the app's code 25 seconds instead of 2 minutes. The program is just as fast (the binaries are
  larger: 25 MB instead of 15).
- **Smoother with big libraries**: the song list only builds the rows on screen. With 1,500 songs listed,
  building each frame takes a fifth of the time it did.
- **An idle player stays idle**: the visualiser stops redrawing the window a second after the music
  stops. Before, it redrew 30 times a second, using about 30 % of a CPU core with nothing playing.
- Playlists list their songs in the playlist's own order (an imported album plays in album order), and
  the playlist names are sorted alphabetically (they came in a different order on every start).
- Long titles in the song list stay on one line instead of wrapping into two clipped half-lines.

### Fixed

- Opening the YouTube dialog and every search briefly froze the window while it checked that yt-dlp
  works. The check now runs in the background, once.

## [1.2.2] - 2026-11-20

### Changed

- Lyrics stay where you scroll them for 10 seconds after you stop, then follow the song again: on the
  phone player (which used to snap back at once), in the terminal client (which used to stay put until
  you pressed Esc) and in the desktop app (which waited 3 seconds).
- The phone player keeps the line being sung in the centre of the lyrics box, also for the first and last
  lines of a song.

### Fixed

- `--about` in 1.2.1 still named the repository's old address.

## [1.2.1] - 2026-11-20

### Fixed

- Through `vrmusic`, tmux showed the terminal client in 256 colours (posterised album art and theme)
  when the terminal didn't announce 24-bit colour, as over SSH. `vrmusic` now tells tmux it can.
- The phone player's lyrics box scrolled past the line being sung, leaving it out of view.
- The phone player showed a broken image for songs without a cover; it shows the app icon now.
- Settings and window state were saved with float noise (`volume = 0.800000011920929`); they're saved
  as written now (`volume = 0.8`).

### Changed

- The phone player's pages use the player's colours (your Omarchy theme or the chosen preset).
- Screenshots in the Tokyo Night theme, and an accurate picture of the iPhone setup.

## [1.2.0] - 2026-11-20

### Added

- **Terminal client** (`vrmusic-tui`), rebuilt on the desktop app's code: library by songs, artists,
  albums, genres, liked, recently and most played, and playlists; search; synced lyrics with timing
  fixes, the Japanese ⇄ romaji switch and furigana; YouTube search and download; playlists (create, add,
  remove, rename, delete, CSV export and import); tag editing; settings and themes (including the live
  Omarchy theme); album art drawn in the terminal; visualiser; media keys and notifications; mouse and
  touch; a layout that fits a phone screen over SSH. `make install` installs it next to the desktop app.
- **Listen on your phone**: `o` in the terminal client moves playback to a page in the phone's browser,
  with album art, synced lyrics and lock-screen controls, reached over Tailscale or an SSH tunnel and
  protected by a secret key. The phone connects with a short address and a 6-digit code instead of a
  long link (which phone terminals cut off when they wrap it). Formats Safari can't play are converted
  with ffmpeg.
- `vrmusic`: starts the terminal client inside tmux (or returns to it), so it keeps playing when an SSH
  connection drops; without tmux it just runs the client.
- `phone_port` setting.

### Changed

- Shown as **vr_hv1's Music Player** (window, header, notifications, media controls, phone page).
  The desktop program stays `lavanda`, as do its config directory and MPRIS name.

- Album-cover squaring moved to a shared module (`src/cover.rs`), used by both programs.

## [1.1.1] - 2026-11-20

### Fixed

- Typing a non-ASCII character (such as `é`) into a colour field in Settings crashed the app.
- `lavanda --about` and `--help` described the original lavanda project and linked to its repository.
- "Search cover online" in the tag editor cut the search short at `&`, `#` or `/` in artist or album names.

### Documentation

- README: the MeCab AUR package is `mecab-git`; added a note for rustup users, a "Known limitations"
  section and the cover search in the privacy table; corrected what `/` and `language` do.

## [1.1.0] - 2026-11-20

The first release of this fork, based on [lavanda](https://github.com/sheep-farm/lavanda) 1.0.1.

### Added

- **Synced lyrics panel**: highlights the line being sung, glides with the song, click to seek, drag to
  resize. Also available beside the cover in the focus layout.
- Lyrics from a `.lrc` file next to the song, embedded lyrics, or LRCLIB, with lookups that understand
  YouTube-style titles and covers.
- Per-song lyrics timing: right-click the current line, or nudge with `[` / `]`.
- **Japanese ⇄ Romaji switch**, with romaji from a matching LRCLIB upload when there is one.
- **Furigana** above kanji, using MeCab when installed and kakasi otherwise.
- **YouTube search and download** through yt-dlp, with thumbnails.
- **Playlist export and import** as a CSV of YouTube IDs.
- **System tray icon** with menu and song tooltip.
- Settings dialog: nine theme presets, glass panels, corner radius, and colour, gradient, image or
  blurred-album-cover backgrounds.
- Adjustable cover size and a mirrored visualiser style.
- `make install` / `make uninstall`.

### Changed

- Shown as **Tort's Music Player** with a Tux icon. The program name and config directory stay `lavanda`.
- Rounded card layout with even spacing; covers are rounded and framed.
- UDEV Gothic NF for text, so Latin and Japanese match. Japanese, Chinese and Korean text no longer
  shows as boxes.
- YouTube thumbnails used as covers are shown whole instead of centre-cropped.
- Bright covers dim the blurred background, and lyrics take a tint that stays readable.
- The spectrum visualiser uses a decibel scale and follows the music's loudness instead of the volume slider.

### Fixed

- The last second of every song was cut off.
- The playback position ran about a second ahead of the audio.
- Files with an unknown length showed no progress.
- yt-dlp downloads failed on YouTube's intermittent HTTP 403 errors; searches took up to a minute.
- Switching between Japanese and romaji moved the highlighted line.
- Lyrics uploads with a translation woven in highlighted the translation.
- Leftover `notify-send` processes piled up.

[3.0.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v3.0.0
[2.0.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v2.0.0
[1.4.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.4.0
[1.3.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.3.1
[1.3.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.3.0
[1.2.2]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.2
[1.2.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.1
[1.2.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.0
[1.1.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.1.1
[1.1.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.1.0

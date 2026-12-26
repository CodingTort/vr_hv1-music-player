# Changelog

All notable changes to this project. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **Artists with their own picture**: the one they chose for their YouTube channel, instead of a song's cover.
  Right-click an artist to switch between the two. Albums get their real covers.
- **Albums and genres are found by themselves** for songs from YouTube, and for others whose file names none, in
  Apple's public music catalogue. That replaces wrong ones such as a song's own title as its album, or the genre
  "Music". Your files aren't changed, and what you type in yourself always counts more. A switch in the settings
  turns it off, together with the pictures (`look_up`).
- **Delete albums and genres** (right-click → **Delete…**; terminal: `X`). Their songs stay in the library; for an
  album, a second button deletes them too, with the 3-day backup. The settings bring deleted ones back.
- **Revert to default** in the settings, for each group and for a whole page, with **Undo**. Terminal: `r` on a
  setting.

### Changed

- **Layouts glide** instead of jumping: the sidebar, the lyrics, the side they are on, the player bar, the
  progress line, the size of the cards, and opening and closing the Now Playing page.
- **The visualiser shows what you hear**: it now keeps time with the sound that leaves the speakers, taking the
  delay of the output (such as Bluetooth headphones) into account, and is drawn 60 times a second instead of 30. With
  the lyrics beside it, that takes 5% of a processor core instead of 3.5%.
- **Lyrics and videos wait for the sound** in the same way, so on slow outputs such as Bluetooth headphones they no
  longer run ahead. If you corrected a song's lyrics by hand because of that, check it again.
- `Ctrl+F` and `/` also work on the Now Playing page: they take you back to the library.

### Fixed

- The progress line along the player bar's edge follows its round corners.
- A song list stays where it was when you come back from the Now Playing page, and search results start at the top.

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

[2.0.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v2.0.0
[1.4.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.4.0
[1.3.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.3.1
[1.3.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.3.0
[1.2.2]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.2
[1.2.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.1
[1.2.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.2.0
[1.1.1]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.1.1
[1.1.0]: https://github.com/CodingTort/vr_hv1-music-player/releases/tag/v1.1.0

//! vrmusic-tui: the terminal client of vr_hv1's Music Player (`vrmusic` runs it in tmux).
//!
//! Shares the GUI's code (audio engine, library, lyrics, YouTube, playlists,
//! themes) and its settings and library data in `~/.config/lavanda`. Over SSH
//! it can send the music to a phone (`o`, see `phone.rs`).

use std::io;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::crossterm::{execute, queue};

// The GUI's modules, shared as they are. Not every function in them is used
// here, which is expected.
#[allow(dead_code, unused_imports)]
#[path = "../audio/mod.rs"]
mod audio;
#[allow(dead_code, unused_imports)]
#[path = "../bot_exchange.rs"]
mod bot_exchange;
#[allow(dead_code)]
#[path = "../catalog.rs"]
mod catalog;
#[allow(dead_code)]
#[path = "../clock.rs"]
mod clock;
#[allow(dead_code)]
#[path = "../config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../cover.rs"]
mod cover;
#[allow(dead_code, unused_imports)]
#[path = "../deleted.rs"]
mod deleted;
#[path = "../discord.rs"]
mod discord;
#[allow(dead_code)]
#[path = "../history.rs"]
mod history;
#[allow(dead_code, unused_imports)]
#[path = "../library/mod.rs"]
mod library;
#[path = "../japanese.rs"]
mod japanese;
#[allow(dead_code)]
#[path = "../lang.rs"]
mod lang;
#[allow(dead_code)]
#[path = "../locale.rs"]
mod locale;
#[allow(dead_code)]
#[path = "../lyrics.rs"]
mod lyrics;
#[path = "../mixes.rs"]
mod mixes;
#[allow(dead_code)]
#[path = "../persist.rs"]
mod persist;
#[allow(dead_code)]
#[path = "../phone/mod.rs"]
mod phone;

#[allow(dead_code)] // only for the phone, to show those the window has found
#[path = "../pictures.rs"]
mod pictures;

#[path = "../playlist_io.rs"]
mod playlist_io;
#[allow(dead_code)]
#[path = "../queue.rs"]
mod queue;
#[allow(dead_code)]
#[path = "../releases.rs"]
mod releases;
#[allow(dead_code)]
#[path = "../search.rs"]
mod search;

#[path = "../state.rs"]
mod state;
#[allow(dead_code)]
#[path = "../stream.rs"]
mod stream;

#[path = "../system.rs"]
#[allow(dead_code)] // (opening links is for the window)
mod system;
#[path = "../tools.rs"]
mod tools;
#[allow(dead_code)]
#[path = "../ui/theme.rs"]
mod theme;
#[path = "../update.rs"]
mod update;
#[allow(dead_code)]
#[path = "../video.rs"]
mod video;
#[allow(dead_code)]
#[path = "../youtube.rs"]
mod youtube;

mod app;
mod art;
mod input;
mod view;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> io::Result<()> {
    let mut start_on_phone = false;
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("vrmusic-tui {VERSION}");
                return Ok(());
            }
            "--phone" => start_on_phone = true,
            "--help" | "-h" => {
                println!("{} (terminal) {VERSION}", audio::mpris::APP_NAME);
                println!("Music player for the terminal, with synced lyrics and phone playback.");
                println!();
                println!("USAGE:");
                println!("    vrmusic-tui [--phone]      (or `vrmusic`, which runs it inside tmux)");
                println!();
                println!("OPTIONS:");
                println!("        --phone      Start with the music playing on your phone");
                println!("    -h, --help       Print this help");
                println!("    -V, --version    Print the version");
                println!();
                println!("Press ? inside for all keys. Settings and library are shared with the");
                println!("desktop app, which may be open at the same time.");
                return Ok(());
            }
            other => {
                eprintln!("vrmusic-tui: unknown option '{other}'");
                eprintln!("Try 'vrmusic-tui --help'.");
                std::process::exit(1);
            }
        }
    }

    // Hands the memory that covers were unpacked in back, as in the desktop app.
    // SAFETY: only sets a number, before there are other threads.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
    }

    config::load();
    locale::load();
    persist::init();
    deleted::purge_expired();
    state::migrate();
    let cfg = config::get();
    theme::reload_with_mode(&cfg.theme_mode, &cfg.theme_preset);

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;

    let mut player = audio::AudioPlayer::spawn(audio::Tuning::from(&*cfg));
    let mut audio_events = player.take_events();
    let (mpris_cmd_tx, mut mpris_cmds) = tokio::sync::mpsc::unbounded_channel();
    let (mpris_tx, mpris_rx) = tokio::sync::mpsc::unbounded_channel();
    audio::mpris::launch(mpris_cmd_tx, mpris_rx, player.clock.clone());
    discord::launch(player.clock.clone());
    let (jobs_tx, mut jobs) = tokio::sync::mpsc::unbounded_channel();

    rt.spawn(tools::keep_fresh());
    let mut app = app::App::new(rt.handle().clone(), jobs_tx, player, mpris_tx);
    if start_on_phone {
        app.toggle_output();
    }

    // Messages the shared code prints (theme changes, audio errors) would
    // land on top of the screen: send them to a log while the UI runs, and
    // put stderr back before a crash report or on the way out.
    let stderr = quiet_stderr();
    let mut terminal = ratatui::init();
    let ratatui_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_stderr(stderr);
        ratatui_hook(info);
    }));
    execute!(io::stdout(), EnableMouseCapture)?;
    // So that pasted text comes as a whole, and not as keys. (Not every
    // terminal can do it.)
    let _ = execute!(io::stdout(), EnableBracketedPaste);
    let result = (|| -> io::Result<()> {
        let mut last_purge = Instant::now();
        while !app.should_quit {
            // Back-up dump: songs deleted more than 3 days ago are removed for
            // good, also while the player stays open.
            if last_purge.elapsed() >= Duration::from_secs(3600) {
                deleted::purge_expired();
                last_purge = Instant::now();
            }
            if app.show_spectrum && app.output == app::Output::Laptop {
                app.spectrum = app.player.live.bars(Instant::now());
            }
            while let Ok(ev) = audio_events.try_recv() {
                app.on_audio(ev);
            }
            while let Ok(cmd) = mpris_cmds.try_recv() {
                app.on_mpris(cmd);
            }
            while let Ok(job) = jobs.try_recv() {
                app.on_job(job);
            }
            app.sync_phone();
            app.tick();

            // In one piece, on terminals that know how: no half-drawn frames.
            queue!(io::stdout(), BeginSynchronizedUpdate)?;
            terminal.draw(|f| view::draw(f, &mut app))?;
            execute!(io::stdout(), EndSynchronizedUpdate)?;

            // Input is handled at once; else only as often as things move.
            if event::poll(app.after_draw())? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => input::on_key(&mut app, key),
                    Event::Mouse(m) => input::on_mouse(&mut app, m),
                    Event::Paste(text) => input::on_paste(&mut app, &text),
                    _ => {}
                }
            }
        }
        Ok(())
    })();

    let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    restore_stderr(stderr);
    app.player.send(audio::AudioCommand::Stop);
    persist::flush();
    result
}

/// (Windows has no such thing as pointing stderr elsewhere for a while.)
#[cfg(not(unix))]
fn quiet_stderr() -> Option<i32> {
    None
}

#[cfg(not(unix))]
fn restore_stderr(_saved: Option<i32>) {}

/// Points stderr at `~/.cache/lavanda/tui.log`; returns the real stderr.
#[cfg(unix)]
fn quiet_stderr() -> Option<i32> {
    use std::os::fd::AsRawFd;
    let dir = system::cache_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("tui.log")).ok()?;
    // SAFETY: plain file-descriptor calls; `log` is open for the duration.
    unsafe {
        let saved = libc::dup(2);
        if saved < 0 {
            return None;
        }
        if libc::dup2(log.as_raw_fd(), 2) < 0 {
            libc::close(saved);
            return None;
        }
        Some(saved)
    }
}

#[cfg(unix)]
fn restore_stderr(saved: Option<i32>) {
    if let Some(fd) = saved {
        // SAFETY: `fd` is the duplicate made by `quiet_stderr`.
        unsafe {
            libc::dup2(fd, 2);
        }
    }
}

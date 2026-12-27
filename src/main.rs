#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod backup;
mod bot_exchange;
mod catalog;
mod clock;
mod config;
mod cover;
mod defaults;
mod deleted;
mod discord;
mod history;
mod japanese;
mod lang;
mod library;
mod locale;
mod looks;
mod lyrics;
mod mixes;
mod once;
mod persist;
mod phone;
mod pictures;
mod playlist_io;
mod queue;
mod releases;
mod search;
mod state;
mod stream;
mod system;
mod tools;
mod tray;
mod ui;
mod update;
mod video;
mod youtube;

use ui::theme;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LICENSE: &str = include_str!("../LICENSE");

fn main() -> iced::Result {
    // Only the first argument matters: every option prints and exits.
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("lavanda {VERSION}");
                std::process::exit(0);
            }
            "--about" => {
                println!("{} {VERSION}", audio::mpris::APP_NAME);
                println!("Music player for Linux, Windows and macOS: synced lyrics with furigana,");
                println!("romaji and translation, YouTube, and your library on your phone.");
                println!("A fork of lavanda (github.com/sheep-farm/lavanda).");
                println!();
                println!("Repository : https://github.com/CodingTort/vr_hv1-music-player");
                println!("License    : MIT");
                std::process::exit(0);
            }
            "--license" => {
                print!("{LICENSE}");
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!("{} {VERSION}", audio::mpris::APP_NAME);
                println!("Music player with synced lyrics, for Linux, Windows and macOS.");
                println!();
                println!("USAGE:");
                println!("    lavanda [OPTIONS]");
                println!();
                println!("OPTIONS:");
                println!("    -h, --help       Print this help message");
                println!("    -V, --version    Print version");
                println!("        --about      About this program");
                println!("        --license    Print the MIT license");
                println!();
                println!("CONFIG:  {}", config::config_path().display());
                std::process::exit(0);
            }
            unknown => {
                eprintln!("lavanda: unknown option '{unknown}'");
                eprintln!("Try 'lavanda --help' for usage.");
                std::process::exit(1);
            }
        }
    }

    // Covers are unpacked in big pieces of memory. glibc keeps such pieces for
    // later once it has seen a few; with a fixed limit it hands them back.
    // SAFETY: only sets a number, before there are other threads.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
    }

    if !once::is_only() {
        println!("The player is open already.");
        return Ok(());
    }

    config::load();
    locale::load();
    let cfg = config::get();
    ui::theme::reload_with_mode(&cfg.theme_mode, &cfg.theme_preset);
    ui::theme::set_corner_radius(cfg.corner_radius);
    persist::init();
    app::run()
}

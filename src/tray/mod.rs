//! The player's icon in the system tray, with a menu.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod icon;
#[cfg(not(target_os = "linux"))]
#[path = "native.rs"]
mod icon;

pub use icon::launch;

#[derive(Debug, Clone, Copy)]
pub enum TrayCommand {
    ShowWindow,
    PlayPause,
    Next,
    Previous,
    Quit,
}

/// The menu, by its items' ids. "-" is a separator.
#[cfg(not(target_os = "macos"))]
const MENU: &[(i32, &str, Option<TrayCommand>)] = &[
    (1, "Show window", Some(TrayCommand::ShowWindow)),
    (2, "Play / Pause", Some(TrayCommand::PlayPause)),
    (3, "Next", Some(TrayCommand::Next)),
    (4, "Previous", Some(TrayCommand::Previous)),
    (5, "-", None),
    (6, "Quit", Some(TrayCommand::Quit)),
];

//! The system's media controls on Windows and macOS: media keys, the lock
//! screen, headset buttons.

use std::sync::Arc;
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use tokio::sync::mpsc;

use super::mpris::{MprisCommand, MprisUpdate, PlaybackStatus, APP_NAME};
use crate::clock::Clock;

pub fn launch(commands: mpsc::UnboundedSender<MprisCommand>, updates: mpsc::UnboundedReceiver<MprisUpdate>, clock: Arc<Clock>) {
    std::thread::spawn(move || {
        if let Err(e) = run(commands, updates, &clock) {
            eprintln!("media controls: {e:?}");
        }
    });
}

fn run(commands: mpsc::UnboundedSender<MprisCommand>, mut updates: mpsc::UnboundedReceiver<MprisUpdate>, clock: &Clock) -> Result<(), souvlaki::Error> {
    let mut controls = MediaControls::new(PlatformConfig { display_name: APP_NAME, dbus_name: "lavanda", hwnd: window() })?;
    controls.attach(move |event| {
        const STEP: i64 = 10;
        let way = |d: SeekDirection| if d == SeekDirection::Forward { 1 } else { -1 };
        let _ = commands.send(match event {
            MediaControlEvent::Play => MprisCommand::Play,
            MediaControlEvent::Pause => MprisCommand::Pause,
            MediaControlEvent::Toggle => MprisCommand::PlayPause,
            MediaControlEvent::Next => MprisCommand::Next,
            MediaControlEvent::Previous => MprisCommand::Previous,
            MediaControlEvent::Stop => MprisCommand::Stop,
            MediaControlEvent::Seek(d) => MprisCommand::SeekBy(way(d) * STEP),
            MediaControlEvent::SeekBy(d, by) => MprisCommand::SeekBy(way(d) * by.as_secs() as i64),
            MediaControlEvent::SetPosition(MediaPosition(to)) => MprisCommand::SeekTo(to),
            MediaControlEvent::SetVolume(v) => MprisCommand::Volume(v as f32),
            MediaControlEvent::SetShuffle(on) => MprisCommand::Shuffle(on),
            MediaControlEvent::Raise => MprisCommand::Raise,
            _ => return,
        });
    })?;
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_time().build() else { return Ok(()) };
    let mut status = PlaybackStatus::Stopped;
    loop {
        // They count on by themselves; now and then they are told again.
        let update = rt.block_on(async { tokio::time::timeout(Duration::from_secs(if clock.is_playing() { 4 } else { 3600 }), updates.recv()).await });
        match update {
            Ok(Some(MprisUpdate::Metadata { title, artist, album, duration_us, art_url })) => {
                let duration = Some(Duration::from_micros(duration_us.max(0) as u64));
                let told = |cover: Option<&str>, controls: &mut MediaControls| controls.set_metadata(MediaMetadata { title: Some(&title), artist: Some(&artist), album: Some(&album), cover_url: cover, duration });
                // A picture it can't read is no reason to show nothing.
                if told(art_url.as_deref(), &mut controls).is_err() {
                    told(None, &mut controls)?;
                }
            }
            Ok(Some(MprisUpdate::Status(s))) => status = s,
            Ok(Some(_)) => continue,
            Ok(None) => return Ok(()),
            Err(_) => {}
        }
        let progress = Some(MediaPosition(clock.position()));
        controls.set_playback(match status {
            PlaybackStatus::Playing => MediaPlayback::Playing { progress },
            PlaybackStatus::Paused => MediaPlayback::Paused { progress },
            PlaybackStatus::Stopped => MediaPlayback::Stopped,
        })?;
    }
}

#[cfg(not(windows))]
fn window() -> Option<*mut std::ffi::c_void> {
    None
}

/// The player's window, once it is there: Windows ties the controls to it.
#[cfg(windows)]
fn window() -> Option<*mut std::ffi::c_void> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};

    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut owner = 0;
        // SAFETY: called by EnumWindows below, whose `found` outlives it.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut owner));
            let mine = owner == std::process::id() && IsWindowVisible(window).as_bool();
            if mine {
                *(found.0 as *mut HWND) = window;
            }
            BOOL::from(!mine)
        }
    }
    loop {
        let mut found = HWND::default();
        // SAFETY: `look` only writes to `found`, and only during the call.
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
        if !found.is_invalid() {
            return Some(found.0);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

//! The system's media controls: media keys, the lock screen, headset buttons.
//! On Linux that is MPRIS over D-Bus; the others are in `controls.rs`.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopStatus {
    None,
    Track,
    Playlist,
}

#[derive(Debug, Clone)]
pub enum MprisCommand {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    SeekTo(Duration),
    /// In seconds, back or forth.
    SeekBy(i64),
    Volume(f32),
    Shuffle(bool),
    Loop(LoopStatus),
    /// Show the window.
    Raise,
}

#[derive(Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum MprisUpdate {
    Metadata {
        title: String,
        artist: String,
        album: String,
        duration_us: i64,
        art_url: Option<String>,
    },
    Status(PlaybackStatus),
    Volume(f64),
    Shuffle(bool),
    Loop(LoopStatus),
}

/// The player's display name: window title, header, notifications and the
/// MPRIS identity. Defined here, not in app.rs, because the terminal client compiles
/// this file too. (The MPRIS bus name stays `lavanda` for playerctl.)
pub const APP_NAME: &str = "vr_hv1's Music Player";

#[cfg(target_os = "linux")]
pub use linux::launch;
#[cfg(not(target_os = "linux"))]
pub use super::controls::launch;

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::Arc;
    use std::time::Duration;

    use mpris_server::zbus::zvariant::ObjectPath;
    use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time};
    use tokio::sync::mpsc;

    use super::{MprisCommand, MprisUpdate, APP_NAME};
    use crate::clock::Clock;

    pub fn launch(
        cmd_tx: mpsc::UnboundedSender<MprisCommand>,
        mut update_rx: mpsc::UnboundedReceiver<MprisUpdate>,
        clock: Arc<Clock>,
    ) {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            // LocalSet é obrigatório: Player usa Rc internamente (não-Send),
            // e o zbus usa spawn_local para suas tasks D-Bus.
            let local = tokio::task::LocalSet::new();
            local.block_on(&rt, async move {
                let player = match Player::builder("lavanda")
                    .identity(APP_NAME)
                    .can_play(true)
                    .can_pause(true)
                    .can_go_next(true)
                    .can_go_previous(true)
                    .can_seek(true)
                    .can_raise(true)
                    .build()
                    .await
                {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("MPRIS: can't be offered to the desktop: {e}");
                        return;
                    }
                };

                let tx = cmd_tx.clone();
                player.connect_play(move |_| {
                    let _ = tx.send(MprisCommand::Play);
                });

                let tx = cmd_tx.clone();
                player.connect_pause(move |_| {
                    let _ = tx.send(MprisCommand::Pause);
                });

                let tx = cmd_tx.clone();
                player.connect_play_pause(move |_| {
                    let _ = tx.send(MprisCommand::PlayPause);
                });

                let tx = cmd_tx.clone();
                player.connect_next(move |_| {
                    let _ = tx.send(MprisCommand::Next);
                });

                let tx = cmd_tx.clone();
                player.connect_previous(move |_| {
                    let _ = tx.send(MprisCommand::Previous);
                });

                let tx = cmd_tx.clone();
                player.connect_stop(move |_| {
                    let _ = tx.send(MprisCommand::Stop);
                });

                let tx = cmd_tx.clone();
                player.connect_seek(move |_, by| {
                    let _ = tx.send(MprisCommand::SeekBy(by.as_secs()));
                });

                let tx = cmd_tx.clone();
                player.connect_set_position(move |_, _, to| {
                    let _ = tx.send(MprisCommand::SeekTo(Duration::from_micros(to.as_micros().max(0) as u64)));
                });

                let tx = cmd_tx.clone();
                player.connect_set_volume(move |_, volume| {
                    let _ = tx.send(MprisCommand::Volume(volume as f32));
                });

                let tx = cmd_tx.clone();
                player.connect_set_shuffle(move |_, on| {
                    let _ = tx.send(MprisCommand::Shuffle(on));
                });

                let tx = cmd_tx.clone();
                player.connect_set_loop_status(move |_, l| {
                    let l = match l {
                        LoopStatus::None => super::LoopStatus::None,
                        LoopStatus::Track => super::LoopStatus::Track,
                        LoopStatus::Playlist => super::LoopStatus::Playlist,
                    };
                    let _ = tx.send(MprisCommand::Loop(l));
                });

                let tx = cmd_tx.clone();
                player.connect_raise(move |_| {
                    let _ = tx.send(MprisCommand::Raise);
                });

                // Executa o loop D-Bus do player em paralelo com o loop de updates.
                // Sem isso, o player registra no D-Bus mas não processa nenhum comando.
                tokio::task::spawn_local(player.run());

                // Desktops ask where the song is. They count on by themselves,
                // but have to be told when it jumps.
                const EVERY: Duration = Duration::from_millis(500);
                let mut last = Duration::ZERO;
                loop {
                    let update = if clock.is_playing() { tokio::time::timeout(EVERY, update_rx.recv()).await } else { Ok(update_rx.recv().await) };
                    let now = clock.position();
                    player.set_position(Time::from_micros(now.as_micros() as i64));
                    if now + Duration::from_secs(1) < last || now > last + Duration::from_secs(2) {
                        player.seeked(player.position()).await.ok();
                    }
                    last = now;
                    let update = match update {
                        Ok(Some(update)) => update,
                        Ok(None) => return,
                        Err(_) => continue,
                    };
                    match update {
                        MprisUpdate::Metadata {
                            title,
                            artist,
                            album,
                            duration_us,
                            art_url,
                        } => {
                            let mut builder = Metadata::builder()
                                .trackid(ObjectPath::from_static_str_unchecked("/org/lavanda/song"))
                                .title(title)
                                .artist([artist])
                                .album(album)
                                .length(Time::from_micros(duration_us));
                            if let Some(url) = art_url {
                                builder = builder.art_url(url);
                            }
                            player.set_metadata(builder.build()).await.ok();
                        }
                        MprisUpdate::Status(s) => {
                            let s = match s {
                                super::PlaybackStatus::Playing => PlaybackStatus::Playing,
                                super::PlaybackStatus::Paused => PlaybackStatus::Paused,
                                super::PlaybackStatus::Stopped => PlaybackStatus::Stopped,
                            };
                            player.set_playback_status(s).await.ok();
                        }
                        MprisUpdate::Volume(v) => {
                            player.set_volume(v).await.ok();
                        }
                        MprisUpdate::Shuffle(s) => {
                            player.set_shuffle(s).await.ok();
                        }
                        MprisUpdate::Loop(l) => {
                            let l = match l {
                                super::LoopStatus::None => LoopStatus::None,
                                super::LoopStatus::Track => LoopStatus::Track,
                                super::LoopStatus::Playlist => LoopStatus::Playlist,
                            };
                            player.set_loop_status(l).await.ok();
                        }
                    }
                }
            });
        });
    }
}

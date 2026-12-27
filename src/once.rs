//! One player at a time. Started again, the one that is running comes to the
//! front instead: two would overwrite each other's settings.

use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// Locked as long as the program runs, however it ends.
static LOCK: Mutex<Option<File>> = Mutex::new(None);
static CALLS: Mutex<Option<UnboundedReceiver<()>>> = Mutex::new(None);

/// Whether this is the only one. If not, the other has been called.
pub fn is_only() -> bool {
    let (called, calls) = unbounded_channel();
    *CALLS.lock().unwrap() = Some(calls);
    let dir = crate::system::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    match lock(&dir, called) {
        Ok(lock) => {
            *LOCK.lock().unwrap() = lock;
            true
        }
        Err(()) => false,
    }
}

/// Gets something each time that somebody starts another one.
pub fn calls() -> Option<UnboundedReceiver<()>> {
    CALLS.lock().unwrap().take()
}

/// The lock in this folder, if it can have one; an error if somebody else has
/// it and has answered.
fn lock(dir: &Path, called: UnboundedSender<()>) -> Result<Option<File>, ()> {
    let Ok(file) = File::options().create(true).write(true).truncate(false).open(dir.join("running.lock")) else { return Ok(None) };
    let note = dir.join("running");
    // (One that is just starting, or on its way out, needs a moment.)
    for _ in 0..20 {
        match file.try_lock() {
            Ok(()) => {
                listen(&note, called);
                return Ok(Some(file));
            }
            Err(TryLockError::WouldBlock) if call(&note).is_some() => return Err(()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
    Ok(None)
}

/// Waits for calls, and leaves a note where and with which word to call.
fn listen(note: &Path, called: UnboundedSender<()>) {
    let Ok(door) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return };
    let Ok(at) = door.local_addr() else { return };
    let word = format!("{:032x}", rand::random::<u128>());
    if std::fs::write(note, format!("{} {word}", at.port())).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for mut caller in door.incoming().flatten() {
            let _ = caller.set_read_timeout(Some(Duration::from_millis(500)));
            let mut said = [0; 32];
            if caller.read_exact(&mut said).is_ok() && said == word.as_bytes() && called.send(()).is_ok() {
                let _ = caller.write_all(b"ok");
            }
        }
    });
}

fn call(note: &Path) -> Option<()> {
    let note = std::fs::read_to_string(note).ok()?;
    let (port, word) = note.split_once(' ')?;
    let wait = Duration::from_millis(500);
    let mut door = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse().ok()?)), wait).ok()?;
    door.set_read_timeout(Some(wait)).ok()?;
    door.write_all(word.as_bytes()).ok()?;
    let mut answer = [0; 2];
    door.read_exact(&mut answer).ok()?;
    (&answer == b"ok").then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_calls_the_first() {
        let dir = std::env::temp_dir().join(format!("lavanda-once-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (called, mut calls) = unbounded_channel();
        let first = lock(&dir, called.clone()).unwrap();
        assert!(first.is_some());
        assert!(calls.try_recv().is_err());
        assert!(lock(&dir, called.clone()).is_err());
        assert_eq!(calls.try_recv(), Ok(()));
        // Once it is gone there can be another, though its note is still there.
        drop(first);
        assert!(lock(&dir, called).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

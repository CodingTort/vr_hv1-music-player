//! The tray icon on Windows. (On a Mac, the Dock does this.)

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::TrayCommand;

#[cfg(not(windows))]
pub fn launch(_commands: UnboundedSender<TrayCommand>, _now_playing: UnboundedReceiver<String>) {}

#[cfg(windows)]
pub fn launch(commands: UnboundedSender<TrayCommand>, now_playing: UnboundedReceiver<String>) {
    std::thread::spawn(move || {
        if let Err(e) = run(commands, now_playing) {
            eprintln!("tray: {e}");
        }
    });
}

#[cfg(windows)]
fn run(commands: UnboundedSender<TrayCommand>, mut now_playing: UnboundedReceiver<String>) -> Result<(), Box<dyn std::error::Error>> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT};

    use crate::audio::mpris::APP_NAME;

    let menu = Menu::new();
    for (id, name, command) in super::MENU {
        match command {
            Some(_) => menu.append(&MenuItem::with_id(id.to_string(), *name, true, None))?,
            None => menu.append(&PredefinedMenuItem::separator())?,
        }
    }
    let picture = image::load_from_memory(crate::app::TUX_PNG)?.thumbnail(32, 32).to_rgba8();
    let (w, h) = picture.dimensions();
    let icon = TrayIconBuilder::new().with_tooltip(APP_NAME).with_icon(Icon::from_rgba(picture.into_raw(), w, h)?).with_menu(Box::new(menu)).with_menu_on_left_click(false).build()?;
    loop {
        // SAFETY: the usual loop of a thread that has a window (the icon's),
        // which wakes at least twice a second.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 500, QS_ALLINPUT);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some((_, _, Some(command))) = super::MENU.iter().find(|(id, ..)| event.id == id.to_string()) {
                commands.send(*command)?;
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => commands.send(TrayCommand::ShowWindow)?,
                TrayIconEvent::Click { button: MouseButton::Middle, button_state: MouseButtonState::Up, .. } => commands.send(TrayCommand::PlayPause)?,
                _ => {}
            }
        }
        while let Ok(song) = now_playing.try_recv() {
            // (Windows cuts it at 127 letters.)
            icon.set_tooltip(Some(if song.is_empty() { APP_NAME } else { &song }))?;
        }
    }
}

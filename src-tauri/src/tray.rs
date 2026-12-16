//! The icon next to the clock. Closing the window only hides it, so SaveShip can keep
//! watching for games that close.

use std::thread;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Window};

use crate::AppState;
use crate::auto_backup::{announce, back_up_everything, notify};

const HINT_FILE: &str = "tray-hint-shown.json";

pub fn create(app: &App) -> tauri::Result<()> {
    // `None::<&str>` means "no keyboard shortcut".
    let open = MenuItem::with_id(app, "open", "Open SaveShip", true, None::<&str>)?;
    let back_up = MenuItem::with_id(app, "back-up", "Back up all now", true, None::<&str>)?;
    let line = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let mut tray = TrayIconBuilder::new()
        .tooltip("SaveShip")
        .menu(&Menu::with_items(app, &[&open, &back_up, &line, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "back-up" => back_up_now(app.clone()),
            "quit" => quit_when_idle(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Hides the window. The first time, says where SaveShip went.
pub fn hide_window(window: &Window) {
    let _ = window.hide();
    let app = window.app_handle();
    let ludusavi = &app.state::<AppState>().ludusavi;
    if ludusavi.load_data::<bool>(HINT_FILE).is_none() {
        let _ = ludusavi.save_data(HINT_FILE, &true);
        notify(
            app,
            "SaveShip is still running next to the clock. Right-click its icon to quit.",
        );
    }
}

fn back_up_now(app: AppHandle) {
    thread::spawn(move || {
        if let Err(problem) = back_up_everything(&app) {
            announce(&app, &problem, true);
        }
    });
}

/// Waits for a running backup or restore to finish before quitting.
fn quit_when_idle(app: AppHandle) {
    thread::spawn(move || {
        let state = app.state::<AppState>();
        let _busy = state.ludusavi.one_at_a_time();
        app.exit(0);
    });
}

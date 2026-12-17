mod auto_backup;
mod backups;
mod cloud_games;
mod custom_games;
mod library;
mod ludusavi;
mod other_folders;
mod posters;
mod running_games;
#[cfg(test)]
mod safety_tests;
mod save_folders;
mod settings;
mod taskbar_icon;
mod tray;

use std::path::PathBuf;

use backups::{BackupReport, RestoreReport};
use library::Library;
use ludusavi::Ludusavi;
use other_folders::FolderContents;
use posters::Posters;
use serde::Serialize;
use settings::Settings;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Windows starts SaveShip with this, so it goes straight to the tray.
const HIDDEN: &str = "--hidden";

/// Things the app creates once at startup and shares between commands.
struct AppState {
    ludusavi: Ludusavi,
    posters: Posters,
}

// A `#[tauri::command]` function can be called from React with `invoke("scan_library")`.
// `Ok` resolves the promise and `Err` rejects it.
// `(async)` runs it in the background, so slow work doesn't freeze the window.

#[tauri::command(async)]
fn get_library(state: State<'_, AppState>) -> Result<Library, String> {
    state.ludusavi.library()
}

#[tauri::command(async)]
fn scan_library(state: State<'_, AppState>) -> Result<(), String> {
    state.ludusavi.scan()
}

#[tauri::command(async)]
fn set_backup_folder(state: State<'_, AppState>, folder: PathBuf) -> Result<(), String> {
    state.ludusavi.set_backup_folder(folder)
}

/// A `Channel` sends values to React while the command is still running.
#[tauri::command(async)]
fn back_up(
    state: State<'_, AppState>,
    name: Option<String>,
    on_progress: Channel<f64>,
) -> Result<BackupReport, String> {
    state
        .ludusavi
        .back_up_with_progress(name.as_deref(), |done| {
            // Only the progress bar depends on this, so never stop a backup for it.
            let _ = on_progress.send(done);
        })
}

/// Restores from SaveShip's own backup folder, or from another one if `folder` is given.
#[tauri::command(async)]
fn restore_backup(
    state: State<'_, AppState>,
    name: String,
    id: String,
    folder: Option<PathBuf>,
) -> Result<RestoreReport, String> {
    match folder {
        Some(folder) => state.ludusavi.restore_from(&folder, &name, &id),
        None => state.ludusavi.restore(&name, &id),
    }
}

/// Lists the backups in a folder, for every game or just the one called `name`.
#[tauri::command(async)]
fn look_in_folder(
    state: State<'_, AppState>,
    folder: PathBuf,
    name: Option<String>,
) -> Result<FolderContents, String> {
    state.ludusavi.look_in_folder(&folder, name.as_deref())
}

#[tauri::command(async)]
fn add_game(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    path: String,
) -> Result<(), String> {
    let paths = app.path();
    // `flatten` skips any folder that Windows couldn't tell us about.
    let too_broad: Vec<PathBuf> = [
        paths.home_dir(),
        paths.document_dir(),
        paths.desktop_dir(),
        paths.download_dir(),
        paths.local_data_dir(),
        paths.data_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    state.ludusavi.add_game(&name, &path, &too_broad)
}

#[tauri::command(async)]
fn remove_added_path(state: State<'_, AppState>, name: String, path: String) -> Result<(), String> {
    state.ludusavi.remove_added_path(&name, &path)
}

#[tauri::command(async)]
fn set_program(
    state: State<'_, AppState>,
    name: String,
    program: Option<PathBuf>,
) -> Result<(), String> {
    state.ludusavi.set_program(&name, program)
}

#[tauri::command]
async fn get_poster(
    state: State<'_, AppState>,
    name: String,
    steam_id: Option<u32>,
) -> Result<Option<PathBuf>, String> {
    let key = state.ludusavi.settings()?.steamgriddb_key;
    state.posters.find(&name, steam_id, &key).await
}

#[tauri::command(async)]
fn set_own_poster(
    state: State<'_, AppState>,
    name: String,
    image: Option<PathBuf>,
) -> Result<(), String> {
    state.posters.set_own(&name, image.as_deref())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AllSettings {
    // `flatten` puts these fields next to the one below instead of inside their own object.
    #[serde(flatten)]
    settings: Settings,
    /// Windows keeps track of this one.
    start_with_windows: bool,
}

#[tauri::command(async)]
fn get_settings(app: AppHandle, state: State<'_, AppState>) -> Result<AllSettings, String> {
    Ok(AllSettings {
        settings: state.ludusavi.settings()?,
        start_with_windows: app.autolaunch().is_enabled().unwrap_or(false),
    })
}

#[tauri::command]
async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    let key = settings.steamgriddb_key.trim();
    if !key.is_empty() && key != state.ludusavi.settings()?.steamgriddb_key {
        state.posters.check_key(key).await?;
    }
    state.ludusavi.save_preferences(settings)
}

#[tauri::command(async)]
fn set_start_with_windows(app: AppHandle, enabled: bool) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("This only works in the installed app.".into());
    }
    let autostart = app.autolaunch();
    let result = if enabled {
        autostart.enable()
    } else {
        autostart.disable()
    };
    result.map_err(|e| format!("Windows didn't allow this change: {e}"))
}

/// Development builds can be pointed at a folder of fake saves instead.
fn fake_data_dir() -> Option<PathBuf> {
    let folder = std::env::var_os("SAVESHIP_DATA_DIR").filter(|_| cfg!(debug_assertions))?;
    Some(folder.into())
}

/// Where SaveShip keeps its settings, scan results and posters.
fn data_dir(app: &tauri::App) -> tauri::Result<PathBuf> {
    match fake_data_dir() {
        Some(folder) => Ok(folder),
        None => app.path().app_local_data_dir(),
    }
}

/// The Documents folder, even if it was moved to OneDrive or another drive. With fake
/// data this is a folder next to it, so trying things out can't touch the real one.
fn documents_dir(app: &tauri::App) -> tauri::Result<PathBuf> {
    match fake_data_dir() {
        Some(folder) => Ok(folder.with_file_name("fake-documents")),
        None => app.path().document_dir(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    taskbar_icon::use_own_app_id();
    let mut builder = tauri::Builder::default();
    // Opening SaveShip twice shows the window that is already there. Development builds
    // skip this, so they can run next to the installed app.
    if !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            tray::show_window(app);
        }));
    }

    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN]),
        ))
        .setup(|app| {
            // Tauri puts the bundled sidecar next to SaveShip's own exe.
            let ludusavi_exe = std::env::current_exe()?.with_file_name("ludusavi.exe");
            let data_dir = data_dir(app)?;
            let posters = Posters::new(data_dir.join("posters"))?;

            // Let the window load images from the poster folder, and nowhere else.
            std::fs::create_dir_all(&posters.folder)?;
            app.asset_protocol_scope()
                .allow_directory(&posters.folder, false)?;

            let ludusavi = Ludusavi::new(ludusavi_exe, data_dir);
            if let Ok(documents) = documents_dir(app) {
                // If this fails there is no backup folder, and the window asks for one.
                let _ = ludusavi.use_default_backup_folder(&documents);
            }
            app.manage(AppState { ludusavi, posters });
            tray::create(app)?;
            if let Some(window) = app.get_webview_window("main") {
                // Only a wrong icon if it fails, so carry on.
                let _ = taskbar_icon::set(&window);
            }
            auto_backup::start(app.handle().clone());
            if !std::env::args().any(|arg| arg == HIDDEN) {
                tray::show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                tray::hide_window(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_library,
            scan_library,
            set_backup_folder,
            back_up,
            restore_backup,
            look_in_folder,
            add_game,
            remove_added_path,
            set_program,
            get_poster,
            set_own_poster,
            get_settings,
            save_settings,
            set_start_with_windows
        ])
        .run(tauri::generate_context!())
        .expect("error while running SaveShip");
}

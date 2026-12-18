mod auto_backup;
mod backups;
mod cloud_games;
mod custom_games;
mod export;
mod find_programs;
mod folder_watch;
mod library;
mod locations;
mod ludusavi;
mod other_folders;
mod posters;
mod recycle_bin;
mod remembered;
mod running_games;
mod running_programs;
#[cfg(test)]
mod safety_tests;
mod save_folders;
mod settings;
mod taskbar_icon;
mod tray;
mod unlisted_saves;

use std::collections::BTreeMap;
use std::path::PathBuf;

use backups::{BackupReport, RestoreReport};
use custom_games::SaveLocations;
use library::Library;
use ludusavi::Ludusavi;
use other_folders::FolderContents;
use posters::Posters;
use running_programs::RunningProgram;
use serde::Serialize;
use settings::Settings;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use unlisted_saves::{EmulatorFolder, OtherPlaces};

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
    state: State<'_, AppState>,
    name: String,
    locations: Vec<String>,
) -> Result<(), String> {
    state.ludusavi.add_game(&name, &locations)
}

#[tauri::command(async)]
fn remove_game(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.ludusavi.remove_game(&name)
}

/// Only for games that SaveShip named itself, before their first backup.
#[tauri::command(async)]
fn rename_game(state: State<'_, AppState>, old: String, new: String) -> Result<(), String> {
    state.ludusavi.rename_game(&old, &new)
}

#[tauri::command(async)]
fn set_emulator_folders(state: State<'_, AppState>, folders: Vec<PathBuf>) -> Result<(), String> {
    state.ludusavi.set_emulator_folders(folders)
}

/// When anything in each folder last changed, in milliseconds since 1970, or null.
#[tauri::command(async)]
fn last_changed(folders: Vec<PathBuf>) -> Vec<Option<u64>> {
    let times = folders
        .iter()
        .map(|folder| save_folders::last_changed(folder));
    times.collect()
}

/// Shows a folder in File Explorer. For a file, shows the folder with the file selected.
#[tauri::command(async)]
fn open_folder(path: PathBuf) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let mut explorer = std::process::Command::new("explorer.exe");
    if path.is_dir() {
        explorer.arg(&path);
    } else if path.is_file() {
        explorer.raw_arg(format!("/select,\"{}\"", path.display()));
    } else {
        return Err(format!("{} isn't there anymore.", path.display()));
    }
    let opened = explorer.spawn();
    opened
        .map(|_| ())
        .map_err(|e| format!("File Explorer didn't open: {e}"))
}

#[tauri::command(async)]
fn get_save_locations(state: State<'_, AppState>, name: String) -> Result<SaveLocations, String> {
    state.ludusavi.save_locations(&name)
}

#[tauri::command(async)]
fn set_save_locations(
    state: State<'_, AppState>,
    name: String,
    locations: Vec<String>,
) -> Result<(), String> {
    state.ludusavi.set_save_locations(&name, &locations)
}

#[tauri::command(async)]
fn reset_save_locations(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.ludusavi.reset_save_locations(&name)
}

/// Looks at one game's saves again. Can take a while if a scan or a backup is running.
#[tauri::command(async)]
fn rescan_game(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.ludusavi.rescan(&name)
}

/// Excludes or includes several games at once. `true` means excluded.
#[tauri::command(async)]
fn set_excluded(state: State<'_, AppState>, changes: BTreeMap<String, bool>) -> Result<(), String> {
    state.ludusavi.set_excluded_games(&changes)
}

#[tauri::command(async)]
fn remove_backups(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.ludusavi.remove_backups(&name)
}

/// Looks for the installed games. `get_library` then says what was found.
#[tauri::command(async)]
fn find_programs(state: State<'_, AppState>) -> Result<(), String> {
    state.ludusavi.find_programs()
}

#[tauri::command(async)]
fn get_running_programs(state: State<'_, AppState>) -> Result<Vec<RunningProgram>, String> {
    state.ludusavi.running_programs()
}

/// Returns how many games were exported.
#[tauri::command(async)]
fn export_backups(
    state: State<'_, AppState>,
    file: PathBuf,
    on_progress: Channel<f64>,
) -> Result<usize, String> {
    state.ludusavi.export_backups(&file, |done| {
        let _ = on_progress.send(done);
    })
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

/// Where to look for saves that Ludusavi misses. Fake data has its own folders for this too.
fn other_places() -> OtherPlaces {
    match fake_data_dir() {
        Some(folder) => OtherPlaces {
            emulators: vec![EmulatorFolder {
                path: folder.with_file_name("fake-emulators"),
                label: "Fake emulator".into(),
                groups: true,
            }],
            libraries: vec![folder.with_file_name("fake-games")],
            ask_steam: false,
        },
        None => OtherPlaces::on_this_pc(),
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

            let mut ludusavi = Ludusavi::new(ludusavi_exe, data_dir);
            ludusavi.places = other_places();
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
            remove_game,
            rename_game,
            set_emulator_folders,
            last_changed,
            open_folder,
            get_save_locations,
            set_save_locations,
            reset_save_locations,
            rescan_game,
            set_program,
            set_excluded,
            remove_backups,
            find_programs,
            get_running_programs,
            export_backups,
            get_poster,
            set_own_poster,
            get_settings,
            save_settings,
            set_start_with_windows
        ])
        .run(tauri::generate_context!())
        .expect("error while running SaveShip");
}

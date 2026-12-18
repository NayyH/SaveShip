import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";

// These types mirror the Rust structs in library.rs, backups.rs, custom_games.rs,
// other_folders.rs, running_programs.rs and settings.rs, all in src-tauri/src.

export interface Library {
  scanned: boolean;
  incomplete: boolean;
  games: Game[];
  backupFolder: string | null;
  backupProblem: string | null;
}

export interface Game {
  name: string;
  steamId: number | null;
  saveBytes: number;
  saveFolders: string[];
  /** The saves are different from the newest backup. */
  changed: boolean;

  /** Left out of the "Back up" button and automatic backups, because it has cloud saves. */
  skipped: boolean;
  /** Left out in the same way, because the user doesn't want to back it up. */
  excluded: boolean;
  /** Newest first. */
  backups: Backup[];
  /** The program chosen by hand, or null. */
  program: string | null;
  /** The program SaveShip found by itself, or null. */
  foundProgram: string | null;
  /** Added by hand and not in Ludusavi's game list, so it can be removed again. */
  addedByHand: boolean;
  /** The emulators its saves came from, such as "RUNE". Empty for other games. */
  sources: string[];
  /** Found in an emulator folder, but only achievements, stats or play time. */
  noSavesConfirmed: boolean;
  /** SaveShip named it and it has no backups yet, so the name can still change. */
  canRename: boolean;
}

export interface Backup {
  id: string;
  when: string;
  bytes: number;
  comment: string | null;
}

export interface SaveLocations {
  locations: SaveLocation[];
  /** True if Ludusavi has its own locations to go back to. */
  canReset: boolean;
}

export interface SaveLocation {
  text: string;
  /** False if there are no saves in it on this PC. */
  found: boolean;
}

export interface BackupReport {
  backedUp: string[];
  unchanged: string[];
  failed: string[];
  skipped: string[];
}

export interface RestoreReport {
  undoId: string | null;
  complete: boolean;
}

/** What is in a folder picked to restore from. */
export interface FolderContents {
  folder: string;
  backups: FoundBackup[];
}

export interface FoundBackup {
  game: string;
  id: string;
  when: string;
  bytes: number;
  /** Where the saves would go. */
  folders: string[];
  /** "nothing": already the same. "adds": writes only files that don't exist yet. */
  effect: "nothing" | "adds" | "replaces";
  /** Why it can't be restored on this PC, or null if it can. */
  problem: string | null;
}

export interface RunningProgram {
  path: string;
  name: string;
  /** The title of its window, or null if it has none. */
  title: string | null;
  /** An image URL, or null. */
  icon: string | null;
  /** The game it seems to belong to, or null. */
  game: string | null;
}

export interface Settings {
  backupFolder: string | null;
  autoBackup: boolean;
  dailyBackup: boolean;
  notify: boolean;
  keepBackups: number;
  skipCloudGames: boolean;
  cloudPlatforms: Record<Platform, boolean>;
  steamgriddbKey: string;
  startWithWindows: boolean;
  /** Folders the user added where Steam emulators keep saves. */
  emulatorFolders: string[];
}

export type Platform = "epic" | "gog" | "origin" | "steam" | "uplay";

export interface BackgroundBackup {
  text: string;
  error: boolean;
}

export const getLibrary = () => invoke<Library>("get_library");

export const scanLibrary = () => invoke<void>("scan_library");

export const setBackupFolder = (folder: string) => invoke<void>("set_backup_folder", { folder });

/**
 * Backs up one game, or every game if no name is given. For every game, `onProgress` is
 * called with how much is done, from 0 to 1.
 */
export const backUp = (name: string | undefined, onProgress: (done: number) => void) =>
  invoke<BackupReport>("back_up", { name, onProgress: new Channel<number>(onProgress) });

/** Restores from SaveShip's own backup folder, or from another one if `folder` is given. */
export const restoreBackup = (name: string, id: string, folder?: string) =>
  invoke<RestoreReport>("restore_backup", { name, id, folder });

/** Lists every backup of one game, or the newest of each game if no name is given. */
export const lookInFolder = (folder: string, name?: string) =>
  invoke<FolderContents>("look_in_folder", { folder, name });

export const addGame = (name: string, locations: string[]) =>
  invoke<void>("add_game", { name, locations });

/** Takes out a game that was added by hand. Its backups go to the Recycle Bin. */
export const removeGame = (name: string) => invoke<void>("remove_game", { name });

/** Only while `canRename` is true. */
export const renameGame = (old: string, name: string) =>
  invoke<void>("rename_game", { old, new: name });

export const setEmulatorFolders = (folders: string[]) =>
  invoke<void>("set_emulator_folders", { folders });

/** When anything in each folder last changed, or null. */
export async function getLastChanged(folders: string[]): Promise<(Date | null)[]> {
  const times = await invoke<(number | null)[]>("last_changed", { folders });
  return times.map((time) => (time === null ? null : new Date(time)));
}

/** Shows a folder in File Explorer. */
export const openFolder = (path: string) => invoke<void>("open_folder", { path });

/** Runs `handle` when games were found in the background. Returns a way to stop. */
export const onLibraryChanged = (handle: () => void) => listen("library-changed", handle);

/** Every place SaveShip looks for a game's saves. */
export const getSaveLocations = (name: string) =>
  invoke<SaveLocations>("get_save_locations", { name });

export const setSaveLocations = (name: string, locations: string[]) =>
  invoke<void>("set_save_locations", { name, locations });

/** Goes back to the locations Ludusavi knows. */
export const resetSaveLocations = (name: string) =>
  invoke<void>("reset_save_locations", { name });

/** Looks at one game's saves again. Waits for a scan or a backup that is running. */
export const rescanGame = (name: string) => invoke<void>("rescan_game", { name });

/** Sets the program that belongs to a game, or forgets it when given null. */
export const setProgram = (name: string, program: string | null) =>
  invoke<void>("set_program", { name, program });

/** Turns backing up games off (true) or on (false), several at once. */
export const setExcluded = (changes: Record<string, boolean>) =>
  invoke<void>("set_excluded", { changes });

/** Moves every backup of a game to the Recycle Bin. */
export const removeBackups = (name: string) => invoke<void>("remove_backups", { name });

/** Looks for the installed games. The library then says what was found. */
export const findPrograms = () => invoke<void>("find_programs");

export const getRunningPrograms = () => invoke<RunningProgram[]>("get_running_programs");

/** Copies every backup into one zip file. Returns how many games are in it. */
export const exportBackups = (file: string, onProgress: (done: number) => void) =>
  invoke<number>("export_backups", { file, onProgress: new Channel<number>(onProgress) });

export const getSettings = () => invoke<Settings>("get_settings");

export const saveSettings = (settings: Settings) => invoke<void>("save_settings", { settings });

export const setStartWithWindows = (enabled: boolean) =>
  invoke<void>("set_start_with_windows", { enabled });

/** Returns an image URL the window can show, or null if there is no poster. */
export async function getPoster(name: string, steamId: number | null): Promise<string | null> {
  const path = await invoke<string | null>("get_poster", { name, steamId });
  return path ? convertFileSrc(path) : null;
}

/** Uses your own image as a poster, or the automatic one when given null. */
export const setOwnPoster = (name: string, image: string | null) =>
  invoke<void>("set_own_poster", { name, image });

/** Runs `handle` after a backup that started in the background. Returns a way to stop. */
export const onBackgroundBackup = (handle: (backup: BackgroundBackup) => void) =>
  listen<BackgroundBackup>("background-backup", (event) => handle(event.payload));

// These open the Windows file picker. They return null if it was cancelled.

export const pickFolder = (title: string) => open({ directory: true, title });

export const pickImage = () =>
  open({
    title: "Choose a poster",
    filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp"] }],
  });

export const pickZipToSave = (name: string) =>
  save({
    title: "Export backups",
    defaultPath: name,
    filters: [{ name: "Zip files", extensions: ["zip"] }],
  });

export const pickProgram = () =>
  open({
    title: "Choose the game's program",
    filters: [{ name: "Programs", extensions: ["exe"] }],
  });

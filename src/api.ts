import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

// These types mirror the Rust structs in library.rs, backups.rs and settings.rs,
// all in src-tauri/src.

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
  /** Another game in the library includes some of the same files. */
  sharesFiles: boolean;
  /** Left out of "Back up all" and automatic backups, because it has cloud saves. */
  skipped: boolean;
  /** Newest first. */
  backups: Backup[];
  addedPaths: string[];
  /** The program chosen by hand, or null when SaveShip finds the game by itself. */
  program: string | null;
}

export interface Backup {
  id: string;
  when: string;
  bytes: number;
  comment: string | null;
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
}

export type Platform = "epic" | "gog" | "origin" | "steam" | "uplay";

export interface BackgroundBackup {
  text: string;
  error: boolean;
}

export const getLibrary = () => invoke<Library>("get_library");

export const scanLibrary = () => invoke<void>("scan_library");

export const setBackupFolder = (folder: string) => invoke<void>("set_backup_folder", { folder });

/** Backs up one game, or every game if no name is given. */
export const backUp = (name?: string) => invoke<BackupReport>("back_up", { name });

export const restoreBackup = (name: string, id: string) =>
  invoke<RestoreReport>("restore_backup", { name, id });

export const addGame = (name: string, path: string) => invoke<void>("add_game", { name, path });

export const removeAddedPath = (name: string, path: string) =>
  invoke<void>("remove_added_path", { name, path });

/** Sets the program that belongs to a game, or forgets it when given null. */
export const setProgram = (name: string, program: string | null) =>
  invoke<void>("set_program", { name, program });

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

export const pickProgram = () =>
  open({
    title: "Choose the game's program",
    filters: [{ name: "Programs", extensions: ["exe"] }],
  });

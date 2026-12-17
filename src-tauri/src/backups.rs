//! Backing up and restoring.
//!
//! The promise this file has to keep: a restore never destroys the current save.
//! The numbered steps in `restore_safely` and the functions below it show how.
//!
//! The backup to restore can be in SaveShip's own folder or in any other one (see
//! `other_folders.rs`). The current save always goes into SaveShip's own folder first.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::library::has_saves;
use crate::ludusavi::{ApiBackup, ApiGame, Change, Ludusavi};
use crate::other_folders::same_folder;
use crate::recycle_bin::recycle;

const BEFORE_RESTORE: &str = "Before a restore";
const CANT_BACK_UP: &str = "Nothing was restored, because your current save couldn't be backed up \
    first. Check its save locations.";
/// Windows limits how long a command can be, so name at most this many games at once.
const NAMES_AT_ONCE: usize = 100;
/// Ludusavi only answers when it is done. So a backup of every game is split into at most
/// this many parts (unless there are very many games), to be able to show progress.
const PARTS: usize = 20;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub id: String,
    /// UTC date and time, in the format JavaScript's `new Date()` reads.
    pub when: String,
    pub bytes: u64,
    pub comment: Option<String>,
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub backed_up: Vec<String>,
    /// Already identical to their newest backup, so no new one was made.
    pub unchanged: Vec<String>,
    pub failed: Vec<String>,
    /// Left out because of the cloud setting. See `cloud_games.rs`.
    pub skipped: Vec<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// The backup that holds the save from just before the restore.
    /// `null` if the restore didn't replace anything.
    pub undo_id: Option<String>,
    /// False if some files could not be written, for example because the game is open.
    pub complete: bool,
}

impl Ludusavi {
    /// Backs up one game, or every game when `game` is `None`.
    pub fn back_up(&self, game: Option<&str>) -> Result<BackupReport, String> {
        self.back_up_with_progress(game, |_| {})
    }

    /// The same, but also calls `progress` with how much is done, from 0 to 1. With just
    /// one game there is nothing to count, so then it is never called.
    pub fn back_up_with_progress(
        &self,
        game: Option<&str>,
        progress: impl Fn(f64),
    ) -> Result<BackupReport, String> {
        let _busy = self.one_at_a_time();
        match game {
            Some(name) => self.make_backup(&[name]),
            None => self.back_up_all(progress),
        }
    }

    /// Backs up every game, except those that are left out.
    fn back_up_all(&self, progress: impl Fn(f64)) -> Result<BackupReport, String> {
        let left_out = self.left_out_games();
        let mut total = BackupReport::default();
        let mut names = Vec::new();
        // If Ludusavi doesn't know one of the names it gets, it backs up nothing at all. So
        // ask it for the names right before. This also says which saves changed.
        for (name, game) in self.preview_backup("--no-manifest-update", None)?.games {
            if left_out.contains(&name) {
                total.skipped.push(name);
            } else if game.change == Change::Same && !game.has_failures() {
                total.unchanged.push(name);
            } else if has_saves(&game) {
                names.push(name);
            }
        }
        self.mark_unchanged(&total.unchanged);
        if names.is_empty() {
            return Ok(total);
        }

        let result = self.back_up_in_parts(&names, &mut total, progress);
        // Every part has different games, so one wait at the end is enough.
        wait_for_a_new_backup_name();
        result.map(|()| total)
    }

    fn back_up_in_parts(
        &self,
        names: &[String],
        total: &mut BackupReport,
        progress: impl Fn(f64),
    ) -> Result<(), String> {
        progress(0.0);
        let part_size = names.len().div_ceil(PARTS).clamp(1, NAMES_AT_ONCE);
        for (index, part) in names.chunks(part_size).enumerate() {
            let part: Vec<&str> = part.iter().map(String::as_str).collect();
            let report = self.run_backup(&part)?;
            total.backed_up.extend(report.backed_up);
            total.unchanged.extend(report.unchanged);
            total.failed.extend(report.failed);
            let done = (index + 1) * part_size;
            progress((done as f64 / names.len() as f64).min(1.0));
        }
        Ok(())
    }

    /// Backs up a game that just closed, and updates its size in the grid. This also
    /// adds a new game to the grid once it has made its first save.
    pub fn back_up_after_playing(&self, game: &str) -> Result<BackupReport, String> {
        let _busy = self.one_at_a_time();
        self.rescan_game(game)?;
        if self.left_out_games().contains(game) {
            return Ok(BackupReport {
                skipped: vec![game.to_string()],
                ..BackupReport::default()
            });
        }
        self.make_backup(&[game])
    }

    /// Replaces the current save with an older backup.
    pub fn restore(&self, game: &str, id: &str) -> Result<RestoreReport, String> {
        let _busy = self.one_at_a_time();
        self.restore_safely(&self.backup_folder()?, game, id)
    }

    /// Restores a backup from the folder `source`. Only call this while holding
    /// `one_at_a_time`.
    pub fn restore_safely(
        &self,
        source: &Path,
        game: &str,
        id: &str,
    ) -> Result<RestoreReport, String> {
        // 1. Make sure the chosen backup is really there and intact.
        let (folder, backups) = self.backups_of(source, game)?;
        let chosen = backups
            .iter()
            .find(|backup| backup.name == id)
            .ok_or("That backup no longer exists.")?;
        check_stored_files(&folder.join(id), &self.preview_restore(source, game, id)?)?;

        // 2. Making the safety backup can push the oldest backup out, and that might be
        //    the very one we want. Locked backups are never deleted, so lock it meanwhile.
        //    Other folders don't get a safety backup, so nothing in them is ever changed.
        let must_lock = !chosen.locked && same_folder(source, &self.backup_folder()?);
        if must_lock {
            self.edit_backup(game, id, &["--lock"])?;
        }
        let result = self.back_up_then_restore(source, game, id);
        // The files it just wrote shouldn't count as the game saving.
        self.note_own_changes();
        if must_lock {
            // If this fails the backup just stays locked, which is harmless.
            let _ = self.edit_backup(game, id, &["--unlock"]);
        }
        result
    }

    fn back_up_then_restore(
        &self,
        source: &Path,
        game: &str,
        id: &str,
    ) -> Result<RestoreReport, String> {
        // 3. If the restore replaces anything, back up the current save first.
        //    If any of it can't be backed up, stop here.
        let mut undo_id = None;
        if !files_replaced_by(&self.preview_restore(source, game, id)?).is_empty() {
            undo_id = Some(self.make_safety_backup(source, game, id)?);
        }

        // 5. Now it is safe to restore.
        let output = self.run_api(&[
            "--no-manifest-update",
            "restore",
            "--force",
            "--api",
            "--no-cloud-sync",
            "--path",
            &source.to_string_lossy(),
            "--backup",
            id,
            "--",
            game,
        ])?;
        // Only affects the size shown in the grid, and the next scan corrects it anyway.
        let _ = self.rescan_game(game);

        let restored = output.games.get(game);
        Ok(RestoreReport {
            undo_id,
            complete: restored.is_some_and(|game| !game.has_failures()),
        })
    }

    /// Backs up the current save into SaveShip's own folder, before the backup `id` in
    /// `source` replaces it. Returns the ID of the backup that holds it.
    fn make_safety_backup(&self, source: &Path, game: &str, id: &str) -> Result<String, String> {
        // The cloud setting doesn't matter here, because the game is named.
        let safety = self.make_backup(&[game]).map_err(|_| CANT_BACK_UP)?;
        if !safety.failed.is_empty() {
            return Err(
                "Nothing was restored, because your current save couldn't be backed up first. \
                 Close the game and try again."
                    .into(),
            );
        }

        // 4. Don't take step 3's word for it. Every file the restore would replace must be
        //    in the newest backup, matching what is on disk right now.
        let own_folder = self.backup_folder()?;
        // Without any backups here, Ludusavi didn't recognize the game or found no saves.
        let (folder, backups) = self
            .backups_of(&own_folder, game)
            .map_err(|_| CANT_BACK_UP)?;
        let newest = backups.last().ok_or(CANT_BACK_UP)?;
        let saved = self.preview_restore(&own_folder, game, &newest.name)?;
        check_stored_files(&folder.join(&newest.name), &saved)?;
        for path in files_replaced_by(&self.preview_restore(source, game, id)?) {
            let item = saved.files.get(&path).or(saved.registry.get(&path));
            if item.is_none_or(|item| item.change != Change::Same) {
                return Err(format!(
                    "Nothing was restored, because {path} would be replaced and isn't in a backup. \
                     Add its folder to the game's save locations first."
                ));
            }
        }
        if !safety.backed_up.is_empty() {
            // Only a label, so carry on if it can't be written.
            let _ = self.edit_backup(game, &newest.name, &["--comment", BEFORE_RESTORE]);
        }
        Ok(newest.name.clone())
    }

    /// Moves all backups of one game to the Recycle Bin. Its current save stays as it is.
    pub fn remove_backups(&self, game: &str) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        self.recycle_backups(game)
    }

    /// The same. Only call this while holding `one_at_a_time`.
    pub fn recycle_backups(&self, game: &str) -> Result<(), String> {
        let own_folder = self.backup_folder()?;
        let (folder, _) = self.backups_of(&own_folder, game)?;
        // Every game has its own folder in there. Never remove anything else.
        let parent = folder.parent();
        if !parent.is_some_and(|parent| same_folder(parent, &own_folder)) {
            return Err(format!("{} is not a game's folder.", folder.display()));
        }
        recycle(&folder)?;
        // Only affects whether the save counts as changed, and the next scan corrects it.
        let _ = self.rescan_game(game);
        Ok(())
    }

    /// Every game's backups, newest first.
    pub fn all_backups(&self) -> Result<BTreeMap<String, Vec<Backup>>, String> {
        let folder = self.backup_folder()?;
        let output = self.run_api(&["backups", "--api", "--path", &folder.to_string_lossy()])?;

        let mut all = BTreeMap::new();
        for (name, game) in output.games {
            let mut list: Vec<Backup> = oldest_first(game.backups)
                .into_iter()
                .map(|backup| Backup {
                    bytes: stored_size(&game.backup_path.join(&backup.name)).1,
                    id: backup.name,
                    when: backup.when,
                    comment: backup.comment,
                })
                .collect();
            list.reverse();
            if !list.is_empty() {
                all.insert(name, list);
            }
        }
        Ok(all)
    }

    /// The folder holding one game's backups, and the backups from oldest to newest.
    fn backups_of(&self, source: &Path, game: &str) -> Result<(PathBuf, Vec<ApiBackup>), String> {
        let path = source.to_string_lossy();
        let mut output = self.run_api(&["backups", "--api", "--path", &path, "--", game])?;
        let found = output
            .games
            .remove(game)
            .ok_or("This game has no backups.")?;
        Ok((found.backup_path, oldest_first(found.backups)))
    }

    /// Backs up the named games.
    fn make_backup(&self, names: &[&str]) -> Result<BackupReport, String> {
        let report = self.run_backup(names)?;
        if !report.backed_up.is_empty() || !report.failed.is_empty() {
            wait_for_a_new_backup_name();
        }
        Ok(report)
    }

    /// Only call this through `make_backup` or `back_up_in_parts`, because of the wait.
    fn run_backup(&self, names: &[&str]) -> Result<BackupReport, String> {
        let folder = self.backup_folder()?;
        let path = folder.to_string_lossy();
        let keep = self.settings()?.keep_backups.to_string();
        let mut args = vec![
            "--no-manifest-update",
            "backup",
            "--force",
            "--api",
            "--no-cloud-sync",
            "--path",
            &path,
            "--format",
            "simple",
            "--full-limit",
            &keep,
            "--differential-limit",
            "0",
            "--",
        ];
        args.extend(names);

        let output = self.run_api(&args)?;
        if names.len() > 1 && !output.errors.unknown_games.is_empty() {
            return Err("The backup stopped, because the game list changed. Try again.".into());
        }
        let mut report = BackupReport::default();
        for (name, game) in output.games {
            if game.has_failures() {
                report.failed.push(name);
            } else if game.change == Change::Same {
                report.unchanged.push(name);
            } else {
                report.backed_up.push(name);
            }
        }
        self.mark_unchanged(&report.backed_up);
        self.mark_unchanged(&report.unchanged);
        Ok(report)
    }

    /// What restoring this backup from the folder `source` would do. Changes nothing.
    pub fn preview_restore(&self, source: &Path, game: &str, id: &str) -> Result<ApiGame, String> {
        let mut output = self.run_api(&[
            "--no-manifest-update",
            "restore",
            "--preview",
            "--force",
            "--api",
            "--path",
            &source.to_string_lossy(),
            "--backup",
            id,
            "--",
            game,
        ])?;
        output
            .games
            .remove(game)
            .ok_or_else(|| "Ludusavi couldn't open that backup.".into())
    }

    /// Changes a backup's label or lock. This is only ever done in SaveShip's own folder.
    fn edit_backup(&self, game: &str, id: &str, change: &[&str]) -> Result<(), String> {
        let folder = self.backup_folder()?;
        let path = folder.to_string_lossy();
        let mut args = vec!["backups", "edit", "--path", &path, "--backup", id];
        args.extend(change);
        args.extend(["--", game]);
        self.run_quiet(&args)
    }
}

/// Files and registry keys that exist now and would change in this restore.
pub fn files_replaced_by(preview: &ApiGame) -> Vec<String> {
    let files = preview.files.iter().filter(|(path, file)| {
        match file.change {
            Change::Same => false,
            // "New" should mean there is no such file yet, but Ludusavi also says it
            // when a running game stops it from reading the file. So look for ourselves,
            // and if even that fails, assume the file is there.
            Change::New => Path::new(path).try_exists().unwrap_or(true),
            _ => true,
        }
    });
    let registry = preview
        .registry
        .iter()
        .filter(|(_, key)| !matches!(key.change, Change::New | Change::Same));
    files
        .chain(registry)
        .map(|(path, _)| path.clone())
        .collect()
}

/// Ludusavi names backups by date and time, down to the second. A second backup of a game
/// within the same second would overwrite the first, so make that impossible.
fn wait_for_a_new_backup_name() {
    thread::sleep(Duration::from_millis(1100));
}

pub fn oldest_first(mut backups: Vec<ApiBackup>) -> Vec<ApiBackup> {
    // These dates sort correctly as plain text, because they are all UTC.
    backups.sort_by(|a, b| a.when.cmp(&b.when));
    backups
}

/// Ludusavi doesn't notice when files are missing from a backup folder, so compare
/// what is stored with what the backup is supposed to contain.
pub fn check_stored_files(folder: &Path, expected: &ApiGame) -> Result<(), String> {
    // SaveShip always makes full backups in plain folders. Zips, "." and partial
    // ("-diff") backups only come from Ludusavi itself and can't be compared this way.
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    if folder.is_file() || folder.ends_with(".") || name.ends_with("-diff") {
        return Ok(());
    }
    let expected_bytes: u64 = expected.files.values().map(|file| file.bytes).sum();
    if stored_size(folder) == (expected.files.len(), expected_bytes) {
        Ok(())
    } else {
        Err(format!(
            "Nothing was restored, because files are missing or damaged in the backup at {}.",
            folder.display()
        ))
    }
}

/// Counts the save files in a backup and adds up their sizes.
fn stored_size(backup: &Path) -> (usize, u64) {
    let Ok(entries) = fs::read_dir(backup) else {
        // Not a folder, so it may be a zip made by Ludusavi itself.
        return fs::metadata(backup).map_or((0, 0), |meta| (1, meta.len()));
    };
    let mut total = (0, 0);
    for entry in entries.flatten() {
        // Save files are always inside folders named after their drive, like `drive-C`.
        // Anything else is Ludusavi's own bookkeeping.
        if entry.file_name().to_string_lossy().starts_with("drive-") {
            let (count, bytes) = folder_size(&entry.path());
            total = (total.0 + count, total.1 + bytes);
        }
    }
    total
}

fn folder_size(folder: &Path) -> (usize, u64) {
    let mut total = (0, 0);
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let (count, bytes) = if meta.is_dir() {
            folder_size(&entry.path())
        } else {
            (1, meta.len())
        };
        total = (total.0 + count, total.1 + bytes);
    }
    total
}

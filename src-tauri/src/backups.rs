//! Backing up and restoring.
//!
//! The promise this file has to keep: a restore never destroys the current save.
//! The numbered steps in `restore` and the functions below it show how.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::ludusavi::{ApiBackup, ApiGame, Change, Ludusavi};

const BEFORE_RESTORE: &str = "Before a restore";
/// Windows limits how long a command can be, so name at most this many games at once.
const NAMES_AT_ONCE: usize = 100;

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
        let _busy = self.one_at_a_time();
        match game {
            Some(name) => self.make_backup(&[name]),
            None => self.back_up_all(),
        }
    }

    /// Backs up every game, except those the cloud setting leaves out.
    fn back_up_all(&self) -> Result<BackupReport, String> {
        let skipped = self.skipped_cloud_games();
        if skipped.is_empty() {
            return self.make_backup(&[]);
        }
        // To leave some out, name all the others. If Ludusavi doesn't know one of the
        // names it backs up nothing at all, so ask it for the names right before.
        let found = self.preview_backup("--no-manifest-update", None)?.games;
        let (skipped, wanted): (Vec<String>, Vec<String>) =
            found.into_keys().partition(|name| skipped.contains(name));

        let mut total = BackupReport {
            skipped,
            ..BackupReport::default()
        };
        for names in wanted.chunks(NAMES_AT_ONCE) {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let report = self.make_backup(&names)?;
            total.backed_up.extend(report.backed_up);
            total.unchanged.extend(report.unchanged);
            total.failed.extend(report.failed);
        }
        Ok(total)
    }

    /// Backs up a game that just closed, and updates its size in the grid. This also
    /// adds a new game to the grid once it has made its first save.
    pub fn back_up_after_playing(&self, game: &str) -> Result<BackupReport, String> {
        let _busy = self.one_at_a_time();
        self.rescan_game(game)?;
        if self.skipped_cloud_games().contains(game) {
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

        // 1. Make sure the chosen backup is really there and intact.
        let (folder, backups) = self.backups_of(game)?;
        let chosen = backups
            .iter()
            .find(|backup| backup.name == id)
            .ok_or("That backup no longer exists.")?;
        check_stored_files(&folder.join(id), &self.preview_restore(game, id)?)?;

        // 2. Making the safety backup can push the oldest backup out, and that might be
        //    the very one we want. Locked backups are never deleted, so lock it meanwhile.
        if !chosen.locked {
            self.edit_backup(game, id, &["--lock"])?;
        }
        let result = self.back_up_then_restore(game, id);
        if !chosen.locked {
            // If this fails the backup just stays locked, which is harmless.
            let _ = self.edit_backup(game, id, &["--unlock"]);
        }
        result
    }

    fn back_up_then_restore(&self, game: &str, id: &str) -> Result<RestoreReport, String> {
        // 3. If the restore replaces anything, back up the current save first.
        //    If any of it can't be backed up, stop here.
        let mut undo_id = None;
        if !self.files_replaced_by(game, id)?.is_empty() {
            undo_id = Some(self.make_safety_backup(game, id)?);
        }

        // 5. Now it is safe to restore.
        let folder = self.backup_folder()?;
        let output = self.run_api(&[
            "--no-manifest-update",
            "restore",
            "--force",
            "--api",
            "--no-cloud-sync",
            "--path",
            &folder.to_string_lossy(),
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

    /// Backs up the current save and returns the ID of the backup that holds it.
    fn make_safety_backup(&self, game: &str, id: &str) -> Result<String, String> {
        // The cloud setting doesn't matter here, because the game is named.
        let safety = self.make_backup(&[game]).map_err(|_| {
            "Nothing was restored, because your current save couldn't be backed up first. \
             If you added this game by hand, add its save folder again."
        })?;
        if !safety.failed.is_empty() {
            return Err(
                "Nothing was restored, because your current save couldn't be backed up first. \
                 Close the game and try again."
                    .into(),
            );
        }

        // 4. Don't take step 3's word for it. Every file the restore would replace must be
        //    in the newest backup, matching what is on disk right now.
        let (folder, backups) = self.backups_of(game)?;
        let newest = backups.last().ok_or("The safety backup is missing.")?;
        let saved = self.preview_restore(game, &newest.name)?;
        check_stored_files(&folder.join(&newest.name), &saved)?;
        for path in self.files_replaced_by(game, id)? {
            let item = saved.files.get(&path).or(saved.registry.get(&path));
            if item.is_none_or(|item| item.change != Change::Same) {
                return Err(format!(
                    "Nothing was restored, because {path} would be replaced and isn't in a backup. \
                     If you added this game by hand, add its save folder again."
                ));
            }
        }
        if !safety.backed_up.is_empty() {
            // Only a label, so carry on if it can't be written.
            let _ = self.edit_backup(game, &newest.name, &["--comment", BEFORE_RESTORE]);
        }
        Ok(newest.name.clone())
    }

    /// Files and registry keys that exist now and would change in a restore.
    fn files_replaced_by(&self, game: &str, id: &str) -> Result<Vec<String>, String> {
        let preview = self.preview_restore(game, id)?;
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
        Ok(files
            .chain(registry)
            .map(|(path, _)| path.clone())
            .collect())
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
    fn backups_of(&self, game: &str) -> Result<(PathBuf, Vec<ApiBackup>), String> {
        let folder = self.backup_folder()?;
        let path = folder.to_string_lossy();
        let mut output = self.run_api(&["backups", "--api", "--path", &path, "--", game])?;
        let found = output
            .games
            .remove(game)
            .ok_or("This game has no backups.")?;
        Ok((found.backup_path, oldest_first(found.backups)))
    }

    /// Backs up the named games, or every game Ludusavi finds if there are no names.
    fn make_backup(&self, names: &[&str]) -> Result<BackupReport, String> {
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
        ];
        if !names.is_empty() {
            args.push("--");
            args.extend(names);
        }

        let output = self.run_api(&args)?;
        if names.len() > 1 && !output.errors.unknown_games.is_empty() {
            return Err("Nothing was backed up, because the game list changed. Try again.".into());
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
        if !report.backed_up.is_empty() || !report.failed.is_empty() {
            // Ludusavi names backups by date and time, down to the second. A second backup
            // within the same second would overwrite the first, so make that impossible.
            thread::sleep(Duration::from_millis(1100));
        }
        self.mark_unchanged(&report.backed_up);
        self.mark_unchanged(&report.unchanged);
        Ok(report)
    }

    /// What restoring this backup would do. Changes nothing.
    fn preview_restore(&self, game: &str, id: &str) -> Result<ApiGame, String> {
        let folder = self.backup_folder()?;
        let mut output = self.run_api(&[
            "--no-manifest-update",
            "restore",
            "--preview",
            "--force",
            "--api",
            "--path",
            &folder.to_string_lossy(),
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

    fn edit_backup(&self, game: &str, id: &str, change: &[&str]) -> Result<(), String> {
        let folder = self.backup_folder()?;
        let path = folder.to_string_lossy();
        let mut args = vec!["backups", "edit", "--path", &path, "--backup", id];
        args.extend(change);
        args.extend(["--", game]);
        self.run_quiet(&args)
    }
}

fn oldest_first(mut backups: Vec<ApiBackup>) -> Vec<ApiBackup> {
    // These dates sort correctly as plain text, because they are all UTC.
    backups.sort_by(|a, b| a.when.cmp(&b.when));
    backups
}

/// Ludusavi doesn't notice when files are missing from a backup folder, so compare
/// what is stored with what the backup is supposed to contain.
fn check_stored_files(folder: &Path, expected: &ApiGame) -> Result<(), String> {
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

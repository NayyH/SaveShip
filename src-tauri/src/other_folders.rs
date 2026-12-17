//! Restoring from a folder the user picks, such as one from another PC or an old drive.
//!
//! The picked folder is only read, never changed. The safety backup goes into SaveShip's
//! own folder, as with every restore. See `restore_safely` in `backups.rs`.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::backups::{RestoreReport, check_stored_files, files_replaced_by, oldest_first};
use crate::custom_games::contains;
use crate::ludusavi::{ApiBackup, ApiGame, Change, Ludusavi};
use crate::save_folders::save_folders;

/// Ludusavi puts this file in every game's backup folder.
const MAPPING_FILE: &str = "mapping.yaml";

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FolderContents {
    /// The folder that holds the backups. This is the one around the picked folder if
    /// the user picked a single game's folder.
    pub folder: PathBuf,
    pub backups: Vec<FoundBackup>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FoundBackup {
    pub game: String,
    pub id: String,
    pub when: String,
    /// Size of the saves in it.
    pub bytes: u64,
    /// Where the saves would go.
    pub folders: Vec<String>,
    pub effect: Effect,
    /// Why this backup can't be restored here, if it can't.
    pub problem: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    /// The current save is already the same.
    Nothing,
    /// Only writes files that don't exist yet.
    Adds,
    /// Replaces at least part of a current save.
    Replaces,
}

impl Ludusavi {
    /// Lists what can be restored from a folder: every backup of `game`, or the newest
    /// backup of each game when `game` is `None`. Changes nothing.
    pub fn look_in_folder(
        &self,
        picked: &Path,
        game: Option<&str>,
    ) -> Result<FolderContents, String> {
        let _busy = self.one_at_a_time();
        // Without it there is no place for a safety backup, so say so right away.
        self.backup_folder()?;

        let (folder, games) = self.games_in_folder(picked)?;
        let backups = match game {
            Some(name) => self.every_backup_of(name, &folder, games)?,
            None => self.newest_backups(&folder, games)?,
        };
        Ok(FolderContents { folder, backups })
    }

    /// Every backup of one game, newest first.
    fn every_backup_of(
        &self,
        game: &str,
        folder: &Path,
        games: Vec<FoundGame>,
    ) -> Result<Vec<FoundBackup>, String> {
        let found = games
            .into_iter()
            .find(|found| found.name == game)
            .ok_or_else(|| format!("No backups of {game} were found in that folder."))?;
        let newest_first = oldest_first(found.backups).into_iter().rev();
        let described = newest_first.map(|backup| {
            let preview = self.preview_restore(folder, game, &backup.name);
            let stored = found.folder.join(&backup.name);
            describe(game, backup, preview, &stored)
        });
        Ok(described.collect())
    }

    /// The newest backup of each game.
    fn newest_backups(
        &self,
        folder: &Path,
        games: Vec<FoundGame>,
    ) -> Result<Vec<FoundBackup>, String> {
        // Without `--backup`, Ludusavi uses each game's newest one. That makes this one
        // quick run for all games together.
        let mut previews = self
            .run_api(&[
                "--no-manifest-update",
                "restore",
                "--preview",
                "--force",
                "--api",
                "--path",
                &folder.to_string_lossy(),
            ])?
            .games;

        let mut newest = Vec::new();
        for found in games {
            let Some(backup) = oldest_first(found.backups).pop() else {
                continue;
            };
            let preview = previews
                .remove(&found.name)
                .ok_or_else(|| "Ludusavi couldn't open this backup.".to_string());
            let stored = found.folder.join(&backup.name);
            newest.push(describe(&found.name, backup, preview, &stored));
        }
        Ok(newest)
    }

    /// Restores a backup that `look_in_folder` found.
    pub fn restore_from(
        &self,
        folder: &Path,
        game: &str,
        id: &str,
    ) -> Result<RestoreReport, String> {
        let _busy = self.one_at_a_time();
        check_destinations(&self.preview_restore(folder, game, id)?)?;
        self.restore_safely(folder, game, id)
    }

    /// Finds the games with backups in a folder, and the folder that really holds them.
    fn games_in_folder(&self, picked: &Path) -> Result<(PathBuf, Vec<FoundGame>), String> {
        if !picked.is_dir() {
            return Err("That folder can't be found.".into());
        }
        let games = self.list_games(picked)?;
        if !games.is_empty() {
            return Ok((picked.to_path_buf(), games));
        }

        // Ludusavi finds nothing in a single game's folder. The folder around it works,
        // so use that and keep only the game that was picked.
        if picked.join(MAPPING_FILE).is_file()
            && let Some(around) = picked.parent()
        {
            let mut games = self.list_games(around)?;
            games.retain(|game| same_folder(&game.folder, picked));
            if !games.is_empty() {
                return Ok((around.to_path_buf(), games));
            }
        }
        Err(
            "No backups were found in that folder. Choose a folder where SaveShip or Ludusavi \
             keeps its backups, or one game's folder inside it."
                .into(),
        )
    }

    fn list_games(&self, folder: &Path) -> Result<Vec<FoundGame>, String> {
        let output = self.run_api(&["backups", "--api", "--path", &folder.to_string_lossy()])?;
        let games = output.games.into_iter().map(|(name, game)| FoundGame {
            name,
            folder: game.backup_path,
            backups: game.backups,
        });
        Ok(games.filter(|game| !game.backups.is_empty()).collect())
    }
}

struct FoundGame {
    name: String,
    folder: PathBuf,
    backups: Vec<ApiBackup>,
}

fn describe(
    game: &str,
    backup: ApiBackup,
    preview: Result<ApiGame, String>,
    stored: &Path,
) -> FoundBackup {
    let mut found = FoundBackup {
        game: game.to_string(),
        id: backup.name,
        when: backup.when,
        bytes: 0,
        folders: Vec::new(),
        effect: Effect::Nothing,
        problem: None,
    };
    match preview {
        Ok(preview) => {
            found.bytes = preview.files.values().map(|file| file.bytes).sum();
            found.folders = save_folders(&preview);
            found.effect = if preview.items().all(|(_, item)| item.change == Change::Same) {
                Effect::Nothing
            } else if files_replaced_by(&preview).is_empty() {
                Effect::Adds
            } else {
                Effect::Replaces
            };
            found.problem = if check_stored_files(stored, &preview).is_err() {
                Some("Files are missing or damaged in this backup.".into())
            } else {
                check_destinations(&preview).err()
            };
        }
        Err(problem) => found.problem = Some(problem),
    }
    found
}

/// Ludusavi puts every file back at the exact path it came from. In a backup from another
/// PC that can be a place that doesn't exist here or belongs to someone else, so refuse it.
fn check_destinations(preview: &ApiGame) -> Result<(), String> {
    let home = std::env::home_dir().ok_or("Windows didn't say where your user folder is.")?;
    preview
        .files
        .keys()
        .try_for_each(|path| check_destination(path, &home))
}

fn check_destination(path: &str, home: &Path) -> Result<(), String> {
    let file = Path::new(path);
    // Linux paths have no drive, so Windows doesn't count them as absolute.
    if !file.is_absolute() || file.components().any(|part| part == Component::ParentDir) {
        return Err(
            "This backup isn't from a Windows PC, so SaveShip can't tell where its saves \
             belong here."
                .into(),
        );
    }
    // The last "ancestor" is the drive itself, like `D:\`.
    if let Some(drive) = file.ancestors().last()
        && !drive.exists()
    {
        let drive = drive.to_string_lossy();
        let drive = drive.trim_end_matches(['/', '\\']);
        return Err(format!(
            "Its saves belong on drive {drive}, which this PC doesn't have."
        ));
    }
    if let [_, users, name, ..] = path.split(['/', '\\']).collect::<Vec<_>>().as_slice()
        && users.eq_ignore_ascii_case("users")
        && !name.eq_ignore_ascii_case("public")
        && !contains(home, file)
    {
        return Err(format!(
            "Its saves belong to another Windows user ({name}), so they would go to the \
             wrong place."
        ));
    }
    Ok(())
}

/// True if both paths lead to the same folder, even when they are written differently.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => contains(&a, &b) && contains(&b, &a),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_places_that_are_not_this_users() {
        let home = Path::new(r"C:\Users\Me");
        let check = |path: &str| check_destination(path, home);

        assert_eq!(check("C:/users/me/AppData/Local/Game/1.sav"), Ok(()));
        assert_eq!(check("C:/Users/Public/Documents/Game/1.sav"), Ok(()));
        assert_eq!(check("C:/Games/Quest/1.sav"), Ok(()));

        let other_user = check("C:/Users/Alex/Documents/1.sav").unwrap_err();
        assert!(other_user.contains("(Alex)"), "{other_user}");
        assert!(check("C:/Users/Me2/Documents/1.sav").is_err());
        assert!(check("C:/Users/Me/../Alex/1.sav").is_err());
        assert!(check("/home/deck/1.sav").is_err());
        // No PC has a drive with this name, so the test works everywhere.
        let no_drive = check("//no-such-pc.invalid/saves/1.sav").unwrap_err();
        assert!(no_drive.contains("doesn't have"), "{no_drive}");
    }
}

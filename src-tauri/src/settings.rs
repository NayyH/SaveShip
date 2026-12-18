//! The user's settings, and reading and writing SaveShip's own small data files.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::cloud_games::Platforms;
use crate::custom_games::{overlap, overlaps};
use crate::ludusavi::{Ludusavi, write_safely};

const FILE: &str = "settings.json";

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// `Option` is Rust's "maybe": a path, or `null` once it reaches TypeScript.
    pub backup_folder: Option<PathBuf>,
    /// Back up a game shortly after it closes.
    pub auto_backup: bool,
    pub daily_backup: bool,
    /// Show a Windows notification after an automatic backup. Problems are always shown.
    pub notify: bool,
    /// How many backups to keep for each game. The oldest beyond this are deleted.
    pub keep_backups: u32,
    /// Don't back up games with cloud support on these platforms.
    pub skip_cloud_games: bool,
    pub cloud_platforms: Platforms,
    pub steamgriddb_key: String,
    /// Programs chosen by hand, for games SaveShip doesn't recognize by itself.
    pub programs: BTreeMap<String, PathBuf>,
    /// Games the user doesn't want to back up.
    pub excluded_games: BTreeSet<String>,
    /// Folders the user added where emulators keep saves. See `unlisted_saves.rs`.
    pub emulator_folders: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            backup_folder: None,
            auto_backup: true,
            daily_backup: false,
            notify: true,
            keep_backups: 10,
            skip_cloud_games: false,
            cloud_platforms: Platforms::default(),
            steamgriddb_key: String::new(),
            programs: BTreeMap::new(),
            excluded_games: BTreeSet::new(),
            emulator_folders: Vec::new(),
        }
    }
}

impl Ludusavi {
    pub fn settings(&self) -> Result<Settings, String> {
        match fs::read_to_string(self.data_dir.join(FILE)) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| format!("SaveShip's settings file is damaged: {e}")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            // Don't fall back to the defaults here. Saving them later would wipe
            // out the real settings.
            Err(e) => Err(format!("SaveShip's settings can't be read: {e}")),
        }
    }

    /// Reads the settings, lets `edit` change them, and writes them back.
    pub fn edit_settings(&self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let _editing = self.editing_settings();
        let mut settings = self.settings()?;
        edit(&mut settings);
        self.save_data(FILE, &settings)
    }

    /// Saves what the settings screen shows. The backup folder, the programs, the excluded
    /// games and the emulator folders are changed elsewhere, so they stay as they are here.
    pub fn save_preferences(&self, new: Settings) -> Result<(), String> {
        self.edit_settings(|settings| {
            *settings = Settings {
                backup_folder: settings.backup_folder.take(),
                programs: std::mem::take(&mut settings.programs),
                excluded_games: std::mem::take(&mut settings.excluded_games),
                emulator_folders: std::mem::take(&mut settings.emulator_folders),
                // Ludusavi accepts up to 255.
                keep_backups: new.keep_backups.clamp(2, 255),
                steamgriddb_key: new.steamgriddb_key.trim().to_string(),
                ..new
            }
        })
    }

    /// The chosen backup folder, or an explanation of why it can't be used.
    pub fn backup_folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .settings()?
            .backup_folder
            .ok_or("Choose a backup folder first.")?;
        // Never create a missing folder here: if a drive is unplugged, backups would
        // quietly go to the wrong place.
        if folder.is_dir() {
            Ok(folder)
        } else {
            Err(format!(
                "The backup folder {} can't be found. Reconnect the drive or choose another folder.",
                folder.display()
            ))
        }
    }

    /// Uses `Documents\SaveShip` if no backup folder was ever chosen. Once there is a
    /// choice it is left alone, even if that folder is missing right now.
    pub fn use_default_backup_folder(&self, documents: &Path) -> Result<(), String> {
        if self.settings()?.backup_folder.is_some() {
            return Ok(());
        }
        let folder = documents.join("SaveShip");
        fs::create_dir_all(&folder)
            .map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
        self.set_backup_folder(folder)
    }

    pub fn set_backup_folder(&self, folder: PathBuf) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        if !folder.is_absolute() || !folder.is_dir() {
            return Err("That folder doesn't exist.".into());
        }
        // A typed folder can have ".." in it. Work that out first, or the checks below
        // could be fooled.
        let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
        // Uninstalling SaveShip can delete its data folder, and the backups with it.
        if overlap(&folder, &self.data_dir) {
            return Err("SaveShip keeps its own files there. Choose a separate folder.".into());
        }
        let custom = self.custom_games()?;
        if custom
            .values()
            .flatten()
            .any(|location| overlaps(location, &folder))
        {
            return Err("That folder is part of a game's saves. Choose a separate one.".into());
        }
        self.edit_settings(|settings| settings.backup_folder = Some(folder))
    }

    /// Chooses which program belongs to a game, or forgets it when `program` is `None`.
    pub fn set_program(&self, game: &str, program: Option<PathBuf>) -> Result<(), String> {
        if let Some(path) = &program
            && !(path.is_absolute() && path.is_file())
        {
            return Err("That program doesn't exist.".into());
        }
        self.edit_settings(|settings| {
            match program {
                Some(path) => settings.programs.insert(game.to_string(), path),
                None => settings.programs.remove(game),
            };
        })
    }

    /// Turns backing up a game off or on. See `remove_backups` for its existing backups.
    /// The window uses `set_excluded_games`.
    #[cfg(test)]
    pub fn set_excluded(&self, game: &str, excluded: bool) -> Result<(), String> {
        self.set_excluded_games(&BTreeMap::from([(game.to_string(), excluded)]))
    }

    /// The same for several games, in one write. `true` means excluded.
    pub fn set_excluded_games(&self, changes: &BTreeMap<String, bool>) -> Result<(), String> {
        self.edit_settings(|settings| {
            for (game, &excluded) in changes {
                if excluded {
                    settings.excluded_games.insert(game.clone());
                } else {
                    settings.excluded_games.remove(game);
                }
            }
        })
    }

    // `<T: ...>` is a generic, as in TypeScript: these work for any type
    // that can be read from or written to JSON.
    pub fn load_data<T: DeserializeOwned>(&self, file: &str) -> Option<T> {
        let text = fs::read_to_string(self.data_dir.join(file)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_data<T: Serialize>(&self, file: &str, data: &T) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string(data).map_err(|e| e.to_string())?;
        write_safely(&self.data_dir.join(file), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ludusavi(test: &str) -> Ludusavi {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("saveship-test-{id}-{test}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        // These tests never start Ludusavi.
        Ludusavi::new(PathBuf::from("no-ludusavi.exe"), folder)
    }

    #[test]
    fn excludes_and_includes_several_games_in_one_write() {
        let ludusavi = ludusavi("exclude-several");
        ludusavi.set_excluded("Old", true).unwrap();
        let changes = BTreeMap::from([
            ("A".to_string(), true),
            ("B".to_string(), true),
            ("Old".to_string(), false),
        ]);
        ludusavi.set_excluded_games(&changes).unwrap();
        let excluded = ludusavi.settings().unwrap().excluded_games;
        assert_eq!(excluded, BTreeSet::from(["A".to_string(), "B".to_string()]));
        // Nothing else changed, and no half-written file was left behind.
        assert_eq!(ludusavi.settings().unwrap().keep_backups, 10);
        assert!(!ludusavi.data_dir.join("settings.part").exists());
        fs::remove_dir_all(&ludusavi.data_dir).unwrap();
    }

    #[test]
    fn never_writes_over_settings_it_cant_read() {
        let ludusavi = ludusavi("exclude-damaged");
        let file = ludusavi.data_dir.join(FILE);
        fs::write(&file, "{ not json").unwrap();
        let changes = BTreeMap::from([("A".to_string(), true)]);
        assert!(ludusavi.set_excluded_games(&changes).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
        fs::remove_dir_all(&ludusavi.data_dir).unwrap();
    }
}

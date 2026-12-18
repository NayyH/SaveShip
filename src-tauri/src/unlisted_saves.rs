//! Saves of games that weren't installed by a store. Ludusavi misses these for two reasons:
//!
//! - Such a copy often has a Steam emulator in it. That keeps the saves in a folder of its
//!   own, named after the game's Steam App ID. Ludusavi's game list only has Steam's folder.
//!   So SaveShip looks for those folders, and gives Ludusavi a small extra game list with
//!   them. The places to look are in `emulator-folders.json`, plus any the user adds.
//! - Some games save in the folder they are installed in. Ludusavi only looks there if it
//!   knows the folder around it, such as `D:\Games`. So SaveShip tells it about those.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOLDERID_LocalAppData, FOLDERID_ProgramData, FOLDERID_PublicDocuments,
    FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

use crate::custom_games::{contains, overlap};
use crate::library::pick_steam_ids;
use crate::locations::escape;
use crate::ludusavi::Ludusavi;

/// Ludusavi thinks that a game in this list is installed in a folder with the same name as
/// the one around the list. So that has to be a name no real game folder has.
const LIST_FOLDER: &str = "saveship-found-saves";
const LIST: &str = "saveship-found-saves/list.json";
/// What SaveShip found, with more detail than Ludusavi's list has room for.
const FOUND: &str = "emulator-games.json";
/// Names for App IDs that Ludusavi's game list doesn't have. Once a name is given, it stays,
/// because the backups are filed under it.
const NAMES: &str = "emulator-names.json";

/// The places to look, built into the app.
const BUILT_IN: &str = include_str!("../emulator-folders.json");

/// A folder where an emulator keeps a folder for each game.
#[derive(Clone, Debug)]
pub struct EmulatorFolder {
    pub path: PathBuf,
    /// Shown next to the game, such as "Goldberg".
    pub label: String,
    /// The folders in it are named after groups, such as RUNE, with the games inside.
    pub groups: bool,
}

/// Where to look, besides the places Ludusavi knows. Empty in tests, so they never look at
/// real saves.
#[derive(Default)]
pub struct OtherPlaces {
    pub emulators: Vec<EmulatorFolder>,
    /// Folders with a folder for each game in them.
    pub libraries: Vec<PathBuf>,
    /// Ask Steam for the names of games that Ludusavi doesn't know. Off in tests.
    pub ask_steam: bool,
}

#[derive(Deserialize)]
struct BuiltIn {
    folders: Vec<BuiltInFolder>,
}

#[derive(Deserialize)]
struct BuiltInFolder {
    path: String,
    label: String,
    #[serde(default)]
    groups: bool,
}

impl OtherPlaces {
    pub fn on_this_pc() -> Self {
        // Every drive letter, because a drive can be connected later.
        let drives = ('A'..='Z').map(|letter| PathBuf::from(format!(r"{letter}:\")));
        let libraries = drives.flat_map(|drive| [drive.join("Games"), drive.join("GOG Games")]);
        Self {
            emulators: built_in_folders(BUILT_IN),
            libraries: libraries.collect(),
            ask_steam: true,
        }
    }
}

fn built_in_folders(json: &str) -> Vec<EmulatorFolder> {
    // A test checks that the file can be read.
    let Ok(file) = serde_json::from_str::<BuiltIn>(json) else {
        return Vec::new();
    };
    let folders = file.folders.into_iter().filter_map(|folder| {
        Some(EmulatorFolder {
            path: windows_folder(&folder.path)?,
            label: folder.label,
            groups: folder.groups,
        })
    });
    folders.collect()
}

/// Turns `<winAppData>/GSE Saves` into the real folder, wherever Windows keeps it.
fn windows_folder(path: &str) -> Option<PathBuf> {
    let (start, rest) = path.split_once('>')?;
    let id = match start {
        "<winPublicDocuments" => FOLDERID_PublicDocuments,
        "<winAppData" => FOLDERID_RoamingAppData,
        "<winLocalAppData" => FOLDERID_LocalAppData,
        "<winDocuments" => FOLDERID_Documents,
        "<winProgramData" => FOLDERID_ProgramData,
        _ => return None,
    };
    let rest = rest.trim_start_matches('/');
    Some(known_folder(&id)?.join(rest.replace('/', "\\")))
}

/// Asks Windows where one of its folders is, such as Documents, even if it was moved.
fn known_folder(id: &GUID) -> Option<PathBuf> {
    // `unsafe` marks calls into Windows itself, which Rust can't check for mistakes.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        // Windows made this text, so it has to free it too.
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

/// A game found in emulator folders.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FoundGame {
    pub id: u32,
    pub folders: Vec<FoundFolder>,
    /// The name came from Steam, from the user, or is "Unknown game", not from Ludusavi.
    pub own_name: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FoundFolder {
    /// The folder named after the App ID.
    pub path: PathBuf,
    pub label: String,
}

impl Ludusavi {
    /// Tells Ludusavi about the saves and game folders it would miss. Returns true if there
    /// is something new, so that scans from before this are out of date.
    /// Only call this while holding `one_at_a_time`.
    pub fn add_unlisted_saves(&self) -> Result<bool, String> {
        let found = self.find_emulator_games()?;
        let list = ludusavi_list(&found);
        let old: Option<Map<String, Value>> = self.load_data(LIST);
        if old.as_ref() != Some(&list) {
            fs::create_dir_all(self.data_dir.join(LIST_FOLDER)).map_err(|e| e.to_string())?;
            self.save_data(LIST, &list)?;
        }
        self.save_data(FOUND, &found)?;

        let _config = self.editing_config();
        let before = self.read_config()?;
        let mut config = before.clone();
        self.use_list(&mut config["manifest"]["secondary"]);
        self.add_libraries(&mut config["roots"]);
        if config != before {
            self.write_config(&config)?;
        }
        Ok(old.unwrap_or_default() != list || config["roots"] != before["roots"])
    }

    /// Looks for games that just made their first save in an emulator folder, and adds them
    /// to the last scan.
    pub fn add_new_emulator_games(&self) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        self.add_unlisted_saves()?;
        let scanned = self.games_with_saves();
        for name in self.emulator_games().into_keys() {
            if !scanned.contains(&name) {
                self.rescan_game(&name)?;
            }
        }
        Ok(())
    }

    /// Games that have saves from a Steam emulator, as of the last scan.
    pub fn emulator_games(&self) -> BTreeMap<String, FoundGame> {
        self.load_data(FOUND).unwrap_or_default()
    }

    /// The game whose saves are in this App ID folder, if SaveShip knows it already.
    pub fn emulator_game_in(&self, folder: &Path) -> Option<String> {
        let games = self.emulator_games().into_iter();
        let mut found = games.filter(|(_, game)| {
            let same = |known: &FoundFolder| contains(&known.path, folder);
            game.folders.iter().any(same)
        });
        found.next().map(|(name, _)| name)
    }

    /// The built-in folders and the user's own.
    pub fn emulator_folders(&self) -> Vec<EmulatorFolder> {
        let mut all = self.places.emulators.clone();
        let own = self
            .settings()
            .map(|s| s.emulator_folders)
            .unwrap_or_default();
        for path in own {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            all.push(EmulatorFolder {
                label: name.unwrap_or_else(|| path.to_string_lossy().into_owned()),
                path,
                groups: true,
            });
        }
        all
    }

    /// Replaces the folders the user added. A scan picks up the change.
    pub fn set_emulator_folders(&self, folders: Vec<PathBuf>) -> Result<(), String> {
        let backups = self.settings()?.backup_folder;
        let mut kept: Vec<PathBuf> = Vec::new();
        for folder in folders {
            if !folder.is_absolute() || !folder.is_dir() {
                return Err(format!("{} doesn't exist.", folder.display()));
            }
            if overlap(&folder, &self.data_dir)
                || backups
                    .as_ref()
                    .is_some_and(|backups| overlap(&folder, backups))
            {
                return Err(format!(
                    "{} has SaveShip's own files or your backups in it. Choose another folder.",
                    folder.display()
                ));
            }
            let same = |known: &PathBuf| contains(known, &folder) && contains(&folder, known);
            if !kept.iter().any(same) {
                kept.push(folder);
            }
        }
        self.edit_settings(|settings| settings.emulator_folders = kept)
    }

    /// Gives a game that Ludusavi doesn't know another name. Only before its first backup,
    /// because the backups are filed under the name.
    pub fn rename_game(&self, old: &str, new: &str) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        let new = new.trim();
        if new.is_empty() {
            return Err("Enter a name.".into());
        }
        let found = self.emulator_games();
        let game = found.get(old).filter(|game| game.own_name);
        let Some(game) = game else {
            return Err(format!("{old} can't be renamed."));
        };
        if self.all_backups()?.contains_key(old) {
            return Err(format!(
                "{old} already has backups, which are filed under this name. It can't be renamed anymore."
            ));
        }
        let taken = found.contains_key(new)
            || self.listed_names()?.contains(new)
            || self.custom_games()?.contains_key(new)
            || self.games_with_saves().contains(new)
            || self.all_backups()?.contains_key(new);
        if taken {
            return Err(format!("There is already a game called {new}."));
        }

        let mut names: BTreeMap<u32, String> = self.load_data(NAMES).unwrap_or_default();
        names.insert(game.id, new.to_string());
        self.save_data(NAMES, &names)?;
        self.edit_settings(|settings| {
            if let Some(program) = settings.programs.remove(old) {
                settings.programs.insert(new.to_string(), program);
            }
            if settings.excluded_games.remove(old) {
                settings.excluded_games.insert(new.to_string());
            }
        })?;
        self.forget_scanned(old)?;
        self.add_unlisted_saves()?;
        self.rescan_game(new)
    }

    /// Every game in the emulator folders, by name.
    fn find_emulator_games(&self) -> Result<BTreeMap<String, FoundGame>, String> {
        let mut games: BTreeMap<String, FoundGame> = BTreeMap::new();
        let saves = emulator_saves(&self.emulator_folders());
        if saves.is_empty() {
            return Ok(games);
        }
        let ids = self.read_game_list("steam-ids.json", pick_steam_ids)?;
        let mut listed: BTreeMap<u32, String> = BTreeMap::new();
        for (name, id) in ids {
            // A few IDs belong to several games, such as a collection. Use the first one.
            listed.entry(id).or_insert(name);
        }
        let mut names: BTreeMap<u32, String> = self.load_data(NAMES).unwrap_or_default();
        let names_before = names.clone();
        // Names used this time only, because Steam couldn't be asked.
        let mut for_now: BTreeMap<u32, String> = BTreeMap::new();

        for save in saves {
            let own_name = !listed.contains_key(&save.id);
            let name = match listed.get(&save.id).or(names.get(&save.id)) {
                Some(name) => name.clone(),
                None => match for_now.get(&save.id) {
                    Some(name) => name.clone(),
                    None => {
                        let (name, lasts) = self.name_for(save.id);
                        if lasts {
                            names.insert(save.id, name.clone());
                        } else {
                            for_now.insert(save.id, name.clone());
                        }
                        name
                    }
                },
            };
            let game = games.entry(name).or_insert_with(|| FoundGame {
                id: save.id,
                folders: Vec::new(),
                own_name,
            });
            game.folders.push(FoundFolder {
                path: save.folder,
                label: save.label,
            });
        }
        if names != names_before {
            self.save_data(NAMES, &names)?;
        }
        Ok(games)
    }

    /// A name for an App ID that Ludusavi doesn't know, and whether it should stay.
    fn name_for(&self, id: u32) -> (String, bool) {
        let unknown = format!("Unknown game ({id})");
        let from_steam = if self.places.ask_steam {
            crate::posters::steam_name(id)
        } else {
            Ok(None)
        };
        match from_steam {
            Ok(None) => (unknown, true),
            // Steam couldn't be asked before, so the game may have been backed up as
            // "Unknown game". Then it keeps that name.
            Ok(Some(name)) => match self.all_backups() {
                Ok(backups) if backups.contains_key(&unknown) => (unknown, true),
                Ok(_) => (name, true),
                Err(_) => (unknown, false),
            },
            Err(_) => (unknown, false),
        }
    }

    /// Makes Ludusavi read the list next to its own.
    fn use_list(&self, secondary: &mut Value) {
        let path = with_slashes(&self.data_dir.join(LIST));
        let mut lists = secondary.as_array().cloned().unwrap_or_default();
        if !lists.iter().any(|list| list["path"] == path) {
            lists.push(json!({ "path": path, "enable": true }));
        }
        *secondary = lists.into();
    }

    fn add_libraries(&self, roots: &mut Value) {
        let Some(roots) = roots.as_array_mut() else {
            return;
        };
        // Backups are in folders with the games' names too, so they would look like games.
        let backups = self.backup_folder().ok();
        let has_backups = |folder: &Path| {
            let backups = backups.as_ref();
            backups.is_some_and(|backups| contains(backups, folder))
        };
        let path_of = |root: &Value| PathBuf::from(root["path"].as_str().unwrap_or_default());
        roots.retain(|root| root["store"] != "other" || !has_backups(&path_of(root)));

        for library in &self.places.libraries {
            let same = |root: &Value| {
                let root = path_of(root);
                contains(&root, library) && contains(library, &root)
            };
            if library.is_dir() && !has_backups(library) && !roots.iter().any(same) {
                roots.push(json!({ "store": "other", "path": with_slashes(library) }));
            }
        }
    }
}

/// The extra game list, in Ludusavi's format.
fn ludusavi_list(games: &BTreeMap<String, FoundGame>) -> Map<String, Value> {
    let mut list = Map::new();
    for (name, game) in games {
        let mut files = Map::new();
        for folder in &game.folders {
            for part in without_links(&folder.path) {
                files.insert(escape(&part), json!({}));
            }
        }
        list.insert(name.clone(), json!({ "files": files }));
    }
    list
}

/// A folder named after an App ID, and where it is.
struct EmulatorSave {
    id: u32,
    folder: PathBuf,
    label: String,
}

/// Every folder named after a Steam App ID: right inside these folders, or one level deeper.
/// Folders that don't exist are skipped.
fn emulator_saves(emulators: &[EmulatorFolder]) -> Vec<EmulatorSave> {
    let mut saves = Vec::new();
    for emulator in emulators {
        for folder in folders_in(&emulator.path) {
            if let Some(id) = app_id(&folder) {
                let label = emulator.label.clone();
                saves.push(EmulatorSave { id, folder, label });
                continue;
            }
            // Such as RUNE or CODEX.
            let group = folder.file_name().map(|name| name.to_string_lossy());
            let label = match group {
                Some(group) if emulator.groups => group.into_owned(),
                _ => emulator.label.clone(),
            };
            for inside in folders_in(&folder) {
                if let Some(id) = app_id(&inside) {
                    let label = label.clone();
                    saves.push(EmulatorSave {
                        id,
                        folder: inside,
                        label,
                    });
                }
            }
        }
    }
    saves
}

/// The real folders in a folder. Links and junctions are left out, because they can lead
/// anywhere.
fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

/// Only names that are all digits, so not "settings" or "+77".
pub fn app_id(folder: &Path) -> Option<u32> {
    let name = folder.file_name()?.to_str()?;
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    name.parse().ok()
}

/// The folder, or if there are links or junctions in it, everything in it except those.
/// Ludusavi would follow them, and back up whatever they lead to.
fn without_links(folder: &Path) -> Vec<PathBuf> {
    if !has_links(folder) {
        return vec![folder.to_path_buf()];
    }
    let mut parts = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            parts.extend(without_links(&entry.path()));
        } else if kind.is_file() {
            parts.push(entry.path());
        }
        // Anything else is a link or a junction.
    }
    parts
}

fn has_links(folder: &Path) -> bool {
    let mut entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.any(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => has_links(&entry.path()),
        Ok(kind) => kind.is_symlink(),
        Err(_) => false,
    })
}

/// True for files that only keep achievements, stats or play time, not progress.
pub fn is_achievement_or_stats(path: &str) -> bool {
    let lower = path.to_lowercase().replace('\\', "/");
    let mut parts = lower.rsplit('/');
    let file = parts.next().unwrap_or_default();
    let folder = parts.next().unwrap_or_default();
    let stem = file.split('.').next().unwrap_or_default();
    let in_folder = matches!(folder, "stats" | "achievements" | "achievement_images");
    let named = stem.starts_with("achievement")
        || matches!(stem, "stats" | "user_stats" | "steam_stats" | "playtime");
    in_folder || named
}

fn with_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_built_in_folders() {
        let folders = built_in_folders(BUILT_IN);
        assert_eq!(folders.len(), 12);
        let public = known_folder(&FOLDERID_PublicDocuments).unwrap();
        assert_eq!(folders[0].path, public.join("Steam"));
        assert!(folders[0].groups);
        let gse = folders.iter().find(|folder| folder.label == "GSE").unwrap();
        assert!(gse.path.ends_with("GSE Saves") && gse.path.is_absolute());
    }

    #[test]
    fn only_digits_are_an_app_id() {
        for (name, id) in [
            ("3669870", Some(3669870)),
            ("+77", None),
            ("settings", None),
        ] {
            assert_eq!(app_id(Path::new(name)), id, "{name}");
        }
        assert_eq!(app_id(Path::new("99999999999")), None, "too big");
    }

    #[test]
    fn tells_achievements_from_saves() {
        for file in [
            "C:/x/77/achievements.json",
            "C:/x/77/stats/1234.bin",
            "C:/x/77/Stats.ini",
            "C:/x/77/playtime.txt",
        ] {
            assert!(is_achievement_or_stats(file), "{file}");
        }
        for file in [
            "C:/x/77/remote/slot-0.sav",
            "C:/x/77/state.sav",
            "C:/x/77/save.dat",
        ] {
            assert!(!is_achievement_or_stats(file), "{file}");
        }
    }
}

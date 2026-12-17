//! Scans for games and puts together the list that the poster grid shows.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use crate::backups::Backup;
use crate::cloud_games::Platforms;
use crate::ludusavi::{ApiGame, ApiOutput, Change, Ludusavi};
use crate::running_games::simplify;
use crate::save_folders::save_folders;
use crate::unlisted_saves::is_achievement_or_stats;

// ---------- What we send to React ----------
// `Serialize` lets Tauri turn these into JSON. `camelCase` gives TypeScript-style names.

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    /// False until the first scan has finished.
    pub scanned: bool,
    /// True when Ludusavi could not read some of the saves.
    pub incomplete: bool,
    pub games: Vec<Game>,
    pub backup_folder: Option<PathBuf>,
    /// Set when the backup folder can't be used, for example an unplugged drive.
    pub backup_problem: Option<String>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub name: String,
    pub steam_id: Option<u32>,
    /// Size of the saves on this PC. 0 when there are only backups.
    pub save_bytes: u64,
    /// Where those saves are.
    pub save_folders: Vec<String>,
    /// The saves are different from the newest backup.
    pub changed: bool,

    /// Only backed up when asked for by name, because of its cloud saves. See
    /// `cloud_games.rs`.
    pub skipped: bool,
    /// The same, because the user doesn't want to back it up.
    pub excluded: bool,
    /// Newest first.
    pub backups: Vec<Backup>,
    /// The program chosen by hand, used to notice when the game closes.
    pub program: Option<PathBuf>,
    /// The program SaveShip found by itself.
    pub found_program: Option<PathBuf>,
    /// Added by hand and not in Ludusavi's game list, so it can be removed again.
    pub added_by_hand: bool,
    /// The emulators its saves came from, such as "RUNE". Empty for other games.
    pub sources: Vec<String>,
    /// Found in an emulator folder, but only achievements, stats or play time.
    pub no_saves_confirmed: bool,
    /// SaveShip named it, and it has no backups yet, so the name can still change.
    pub can_rename: bool,
}

// ---------- Files SaveShip keeps in its data folder ----------

/// The last scan, kept so the grid can appear instantly at the next launch.
#[derive(Serialize, Deserialize)]
struct LastScan {
    incomplete: bool,
    /// Each game's name and the size of its saves.
    games: BTreeMap<String, u64>,
    /// More about each game. Files from before version 1.1 don't have this, and
    /// `default` makes it empty for them.
    #[serde(default)]
    details: BTreeMap<String, ScanDetails>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ScanDetails {
    save_folders: Vec<String>,
    changed: bool,
    /// Every file only keeps achievements, stats or play time.
    only_extras: bool,
}

impl LastScan {
    /// Adds or updates a game, or takes it out if it has no saves anymore.
    fn set(&mut self, name: &str, game: Option<&ApiGame>) {
        let Some(game) = game.filter(|game| has_saves(game)) else {
            self.games.remove(name);
            self.details.remove(name);
            return;
        };
        self.games.insert(name.to_string(), save_bytes(game));
        let files = game.files.iter();
        let mut on_this_pc = files.filter(|(_, file)| file.change != Change::Removed);
        let details = ScanDetails {
            save_folders: save_folders(game),
            changed: game.change == Change::Different,
            only_extras: game.registry.is_empty()
                && on_this_pc.all(|(path, _)| is_achievement_or_stats(path)),
        };
        self.details.insert(name.to_string(), details);
    }
}

/// Something picked out of Ludusavi's game list, kept so the 10 MB list isn't
/// read on every launch.
#[derive(Serialize, Deserialize)]
struct FromGameList<T> {
    list_modified: u64,
    data: T,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ListedGame {
    steam: ListedSteam,
    /// The platforms that keep this game's saves in their cloud.
    pub cloud: Platforms,
    /// Set when this is only another name for a game.
    alias: Option<String>,
    /// The keys are folder names. The values are always empty.
    install_dir: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListedSteam {
    id: Option<u32>,
}

pub type GameList = BTreeMap<String, ListedGame>;

/// Simplified folder names, and the games that get installed in them.
pub type GameFolders = BTreeMap<String, BTreeSet<String>>;

// Rust lets one type have several `impl` blocks, so each file adds its own methods.
impl Ludusavi {
    /// Finds every game with saves on this PC. Copies and changes no saves.
    pub fn scan(&self) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        // This needs Ludusavi's game list, which the very first scan still has to download.
        // If it goes wrong, the rest of the scan is still worth having.
        let is_first = self.game_list_modified() == 0;
        if !is_first {
            let _ = self.add_unlisted_saves();
        }
        let mut output = self.preview_backup("--try-manifest-update", None)?;
        if is_first && self.add_unlisted_saves().unwrap_or(false) {
            output = self.preview_backup("--no-manifest-update", None)?;
        }
        let mut scan = LastScan {
            incomplete: output.errors.some_games_failed,
            games: BTreeMap::new(),
            details: BTreeMap::new(),
        };
        for (name, game) in &output.games {
            scan.set(name, Some(game));
        }
        self.save_last_scan(&scan)?;
        self.count_scan();
        Ok(())
    }

    /// What a backup of one game, or of every game, would do. Changes nothing.
    pub fn preview_backup(&self, update: &str, game: Option<&str>) -> Result<ApiOutput, String> {
        let mut args = vec![update, "backup", "--preview", "--api"];
        // Given the backup folder, Ludusavi also says what changed since the last backup.
        let folder = self.backup_folder().ok();
        let path = folder.as_ref().map(|folder| folder.to_string_lossy());
        if let Some(path) = &path {
            args.extend(["--path", path]);
        }
        if let Some(name) = game {
            args.extend(["--", name]);
        }
        self.run_api(&args)
    }

    /// Updates one game in the last scan, which is much quicker than a full scan.
    /// Only call this while holding `one_at_a_time`.
    pub fn rescan_game(&self, name: &str) -> Result<(), String> {
        let Some(mut last) = self.last_scan() else {
            return Ok(()); // The first full scan will pick the game up.
        };
        // The game may have made its first save just now.
        let _ = self.add_unlisted_saves();
        let output = self.preview_backup("--no-manifest-update", Some(name))?;
        last.set(name, output.games.get(name));
        self.save_last_scan(&last)
    }

    /// Notes that these games are the same as their newest backup now.
    /// Only call this while holding `one_at_a_time`.
    pub fn mark_unchanged(&self, names: &[String]) {
        let Some(mut last) = self.last_scan() else {
            return;
        };
        for name in names {
            if let Some(details) = last.details.get_mut(name) {
                details.changed = false;
            }
        }
        // Only affects how the game is shown, and the next scan corrects it anyway.
        let _ = self.save_last_scan(&last);
    }

    /// Combines the last scan, the backups and the games added by hand.
    pub fn library(&self) -> Result<Library, String> {
        let _busy = self.one_at_a_time();
        let last_scan = self.last_scan();
        let mut settings = self.settings()?;
        let mut library = Library {
            scanned: last_scan.is_some(),
            backup_folder: settings.backup_folder,
            ..Library::default()
        };
        let mut games: BTreeMap<String, Game> = BTreeMap::new();

        // `entry(name).or_default()` finds the game, or adds an empty one.
        if let Some(scan) = last_scan {
            library.incomplete = scan.incomplete;
            for (name, bytes) in scan.games {
                games.entry(name).or_default().save_bytes = bytes;
            }
            for (name, details) in scan.details {
                let game = games.entry(name).or_default();
                game.save_folders = details.save_folders;
                game.changed = details.changed;
                game.no_saves_confirmed = details.only_extras;
            }
        }
        if library.backup_folder.is_some() {
            match self.all_backups() {
                Ok(backups) => {
                    for (name, list) in backups {
                        games.entry(name).or_default().backups = list;
                    }
                }
                Err(problem) => library.backup_problem = Some(problem),
            }
        }
        let custom: BTreeSet<String> = self.custom_games()?.into_keys().collect();
        for name in &custom {
            games.entry(name.clone()).or_default();
        }
        // Without Ludusavi's list, no game offers to be removed.
        let listed = self.listed_names().ok();
        let is_added_by_hand = |name: &String| {
            custom.contains(name) && listed.as_ref().is_some_and(|listed| !listed.contains(name))
        };

        let steam_ids = self
            .read_game_list("steam-ids.json", pick_steam_ids)
            .unwrap_or_default();
        let skipped = self.skipped_cloud_games();
        let mut found = self.found_programs();
        let emulator_games = self.emulator_games();
        for (name, mut game) in games {
            game.skipped = skipped.contains(&name);
            game.excluded = settings.excluded_games.contains(&name);
            game.steam_id = steam_ids.get(&name).copied();
            let only_extras = std::mem::take(&mut game.no_saves_confirmed);
            if let Some(emulator) = emulator_games.get(&name) {
                game.steam_id = game.steam_id.or(Some(emulator.id));
                let labels = emulator.folders.iter().map(|folder| folder.label.clone());
                game.sources = labels.collect::<BTreeSet<String>>().into_iter().collect();
                // Only for these, because the list of such files is made for emulators.
                game.no_saves_confirmed = only_extras;
                game.can_rename = emulator.own_name && game.backups.is_empty();
            }
            game.program = settings.programs.remove(&name);
            game.found_program = found.remove(&name).map(|found| found.program);
            game.added_by_hand = is_added_by_hand(&name);
            game.name = name;
            library.games.push(game);
        }
        Ok(library)
    }

    /// Names of the games that had saves in the last scan.
    pub fn games_with_saves(&self) -> BTreeSet<String> {
        self.last_scan()
            .map(|scan| scan.games.into_keys().collect())
            .unwrap_or_default()
    }

    /// The folder names every known game uses.
    pub fn game_folders(&self) -> Result<GameFolders, String> {
        let _busy = self.one_at_a_time();
        self.read_game_list("game-folders.json", pick_folders)
    }

    /// The same, but as they were last time. This never has to wait for a scan to finish.
    pub fn last_game_folders(&self) -> GameFolders {
        self.load_data::<FromGameList<GameFolders>>("game-folders.json")
            .map(|saved| saved.data)
            .unwrap_or_default()
    }

    fn last_scan(&self) -> Option<LastScan> {
        self.load_data("last-scan.json")
    }

    fn save_last_scan(&self, scan: &LastScan) -> Result<(), String> {
        self.save_data("last-scan.json", scan)
    }

    /// When Ludusavi last updated its game list, in seconds.
    pub fn game_list_modified(&self) -> u64 {
        fs::metadata(self.config_dir().join("manifest.yaml"))
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |age| age.as_secs())
    }

    /// Runs `pick` on the game list, or reuses its saved result if the list is unchanged.
    pub fn read_game_list<T: Serialize + DeserializeOwned>(
        &self,
        file: &str,
        pick: fn(GameList) -> T,
    ) -> Result<T, String> {
        self.until_the_list_changes(file, || {
            let json = self.run_json(&["--no-manifest-update", "manifest", "show", "--api"])?;
            Ok(pick(parse_game_list(&json)?))
        })
    }

    /// Runs `make`, or reuses its saved result if Ludusavi's game list is unchanged.
    pub fn until_the_list_changes<T: Serialize + DeserializeOwned>(
        &self,
        file: &str,
        make: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let list_modified = self.game_list_modified();
        if let Some(saved) = self.load_data::<FromGameList<T>>(file)
            && saved.list_modified == list_modified
        {
            return Ok(saved.data);
        }
        let made = FromGameList {
            list_modified,
            data: make()?,
        };
        // Failing to save this only makes the next launch slower, so ignore it.
        let _ = self.save_data(file, &made);
        Ok(made.data)
    }

    /// Takes a game out of the last scan.
    /// Only call this while holding `one_at_a_time`.
    pub fn forget_scanned(&self, name: &str) -> Result<(), String> {
        let Some(mut last) = self.last_scan() else {
            return Ok(());
        };
        last.set(name, None);
        self.save_last_scan(&last)
    }
}

/// "Removed" files are only in the newest backup, not on this PC.
pub fn has_saves(game: &ApiGame) -> bool {
    game.items().any(|(_, item)| item.change != Change::Removed)
}

fn save_bytes(game: &ApiGame) -> u64 {
    let files = game.files.values();
    let included = files.filter(|file| !file.ignored && file.change != Change::Removed);
    included.map(|file| file.bytes).sum()
}

fn parse_game_list(json: &str) -> Result<GameList, String> {
    serde_json::from_str(json).map_err(|e| format!("Could not read Ludusavi's game list: {e}"))
}

pub fn pick_steam_ids(list: GameList) -> BTreeMap<String, u32> {
    list.into_iter()
        .filter_map(|(name, game)| game.steam.id.map(|id| (name, id)))
        .collect()
}

fn pick_folders(list: GameList) -> GameFolders {
    let mut folders = GameFolders::new();
    for (name, game) in list {
        let real_name = game.alias.as_ref().unwrap_or(&name);
        // Games are usually installed in a folder with their own name, so count that too.
        for folder in game.install_dir.keys().chain([&name]) {
            let games = folders.entry(simplify(Path::new(folder))).or_default();
            games.insert(real_name.clone());
        }
    }
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_game_list() {
        let json = r#"{
            "Portal 2": {"steam": {"id": 620}, "installDir": {"Portal 2 (x64)": {}}},
            "Portal Two": {"alias": "Portal 2"},
            "Other": {}
        }"#;
        let ids = pick_steam_ids(parse_game_list(json).unwrap());
        assert_eq!(ids.get("Portal 2"), Some(&620));
        assert_eq!(ids.len(), 1);

        let folders = pick_folders(parse_game_list(json).unwrap());
        let portal = BTreeSet::from(["Portal 2".to_string()]);
        for folder in ["portal2", "portal2x64", "portaltwo"] {
            assert_eq!(folders.get(folder), Some(&portal), "{folder}");
        }
    }

    #[test]
    fn reads_a_scan_saved_by_version_1_0() {
        let json = r#"{"incomplete":false,"games":{"Portal 2":123}}"#;
        let scan: LastScan = serde_json::from_str(json).unwrap();
        assert_eq!(scan.games.get("Portal 2"), Some(&123));
        assert!(scan.details.is_empty());
    }
}

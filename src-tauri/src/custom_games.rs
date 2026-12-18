//! Games added by hand, and games whose save locations were changed. They are stored in
//! SaveShip's own copy of Ludusavi's config file, under `customGames`.
//!
//! Ludusavi combines such an entry with its own game list in one of two ways:
//! - "extend" adds locations to the ones in the list, which can still get updates.
//! - "override" replaces them. That is the only way to leave one out.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::locations::{check, from_user, is_registry_key, to_user};
use crate::ludusavi::{ApiGame, Ludusavi, write_safely};

/// What the window shows about a game's save locations.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SaveLocations {
    pub locations: Vec<SaveLocation>,
    /// True if Ludusavi has its own locations to go back to.
    pub can_reset: bool,
}

#[derive(Serialize, Debug)]
pub struct SaveLocation {
    pub text: String,
    /// False if there are no saves in it on this PC.
    pub found: bool,
}

/// Where Ludusavi looks for one game's saves, in its own format.
struct Known {
    /// From Ludusavi's game list. Empty when they are overridden.
    listed: Vec<String>,
    /// From the config file.
    custom: Vec<String>,
    overridden: bool,
    /// The folder names the game can be installed in.
    install_folders: Vec<String>,
}

impl Known {
    fn all(&self) -> Vec<String> {
        [self.listed.as_slice(), &self.custom].concat()
    }
}

/// A game in Ludusavi's game list, with the custom games already worked into it.
#[derive(Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct ListedPaths {
    files: BTreeMap<String, ListedPath>,
    registry: BTreeMap<String, ListedPath>,
    install_dir: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct ListedPath {
    /// It applies if any of these is true, or if there are none.
    when: Vec<Condition>,
}

#[derive(Deserialize, Clone)]
struct Condition {
    os: Option<String>,
}

impl ListedPath {
    fn is_for_windows(&self) -> bool {
        let is_windows = |when: &Condition| when.os.as_ref().is_none_or(|os| os == "windows");
        self.when.is_empty() || self.when.iter().any(is_windows)
    }
}

/// What one game's entry in the game lists comes from: its name, the config file, and when
/// each game list file last changed. If none of it changed, neither did the entry.
pub type ListsKey = (String, Option<Vec<u8>>, Vec<Option<(SystemTime, u64)>>);

// The functions that change save locations only hold `editing_config`, not
// `one_at_a_time`, so they never wait for a scan or a backup. Even a restore that is
// running is safe: its last check before it writes anything doesn't depend on the
// locations. Ludusavi reads the config once when it starts, and it is always replaced in
// one step, so a scan or backup sees either the old or the new one. The game is scanned
// again afterwards with `rescan`.
impl Ludusavi {
    pub fn save_locations(&self, name: &str) -> Result<SaveLocations, String> {
        // Also keeps the folder `look_in` uses to itself.
        let _config = self.editing_config();
        let known = self.known_locations(name)?;
        let all = known.all();
        let found = self.look_in(name, &all, &known.install_folders)?;
        let locations = all.iter().zip(found).map(|(location, saves)| SaveLocation {
            text: to_user(location),
            found: saves.items().next().is_some(),
        });
        Ok(SaveLocations {
            locations: locations.collect(),
            can_reset: known.overridden || !(known.listed.is_empty() || known.custom.is_empty()),
        })
    }

    /// Adds save locations to a game, or adds a new game.
    pub fn add_game(&self, name: &str, locations: &[String]) -> Result<(), String> {
        let _config = self.editing_config();
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter the game's name.".into());
        }
        let added = tidy_up(locations);
        if added.is_empty() {
            return Err("Enter where its saves are.".into());
        }
        let known = self.known_locations(name)?;
        let all = [known.all(), added].concat();
        self.change_locations(name, &known, all)
    }

    /// Replaces the whole list of save locations. Saves and backups stay where they are.
    pub fn set_save_locations(&self, name: &str, locations: &[String]) -> Result<(), String> {
        let _config = self.editing_config();
        let known = self.known_locations(name)?;
        self.change_locations(name, &known, tidy_up(locations))
    }

    /// Goes back to the locations in Ludusavi's game list.
    pub fn reset_save_locations(&self, name: &str) -> Result<(), String> {
        let _config = self.editing_config();
        self.save_custom_game(name, None)
    }

    /// Looks at one game's saves again, after its locations changed. This waits for a scan
    /// or a backup that is running, so the window calls it in the background.
    pub fn rescan(&self, name: &str) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        self.rescan_game(name)
    }

    fn change_locations(&self, name: &str, known: &Known, all: Vec<String>) -> Result<(), String> {
        // Trust what was there before, even if it doesn't exist right now.
        let before = known.all();
        let is_new = |location: &&String| !before.contains(location);
        let new: Vec<String> = all.iter().filter(is_new).cloned().collect();
        new.iter().try_for_each(|location| check(location))?;
        if let Ok(backups) = self.backup_folder() {
            let in_backups = |path: &String| contains(&backups, Path::new(path));
            let around_backups = |location: &String| overlaps(location, &backups);
            let found = self.look_in(name, &new, &known.install_folders)?;
            if new.iter().any(around_backups)
                || found.iter().any(|saves| saves.files.keys().any(in_backups))
            {
                return Err(
                    "A location overlaps your backup folder. Choose the game's own folder.".into(),
                );
            }
        }

        let keeps_listed = known.listed.iter().all(|location| all.contains(location));
        if known.overridden || !keeps_listed {
            if all.is_empty() {
                return Err(
                    "Keep at least one location. To stop backing up this game, exclude it.".into(),
                );
            }
            // Overriding also replaces the folders it can be installed in, so pass them on.
            let game = custom_game(name, "override", &all, &known.install_folders);
            return self.save_custom_game(name, Some(game));
        }
        let mut added = all;
        added.retain(|location| !known.listed.contains(location));
        let game = custom_game(name, "extend", &added, &[]);
        self.save_custom_game(name, (!added.is_empty()).then_some(game))
    }

    /// Replaces the game's entry in the config file, or removes it.
    /// Only call this while holding `editing_config`.
    fn save_custom_game(&self, name: &str, entry: Option<Value>) -> Result<(), String> {
        let mut config = self.read_config()?;
        let games = config["customGames"]
            .as_array_mut()
            .ok_or("Could not read the list of added games.")?;
        games.retain(|game| game["name"] != name);
        games.extend(entry);
        self.write_config(&config)
    }

    /// Takes a game that was added by hand out of SaveShip. Its backups go to the Recycle
    /// Bin. Its saves stay where they are.
    pub fn remove_game(&self, name: &str) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        let listed = self.listed_names()?;
        if listed.contains(name) || !self.custom_games()?.contains_key(name) {
            return Err(format!(
                "{name} wasn't added by hand, so it can't be removed."
            ));
        }
        // Ludusavi only finds the backups of a game it knows, so these go first. If the
        // backup folder can't be read, stop: the game would come back with its backups.
        if self.all_backups()?.contains_key(name) {
            self.recycle_backups(name)?;
        }
        {
            // The braces let go of the lock right after.
            let _config = self.editing_config();
            self.save_custom_game(name, None)?;
        }
        self.forget_scanned(name)?;
        self.edit_settings(|settings| {
            settings.programs.remove(name);
            settings.excluded_games.remove(name);
        })
    }

    /// The names in Ludusavi's own game lists, without the games in the config file.
    pub fn listed_names(&self) -> Result<BTreeSet<String>, String> {
        if self.game_list_modified() == 0 {
            return Ok(BTreeSet::new()); // There is no game list yet, or it is turned off.
        }
        self.until_the_list_changes("listed-names.json", || {
            // Ludusavi always mixes the games from the config file into its list. So read
            // the list as an extra list, with a config file of its own that has none.
            let list = self.config_dir().join("manifest.yaml");
            let list = list.to_string_lossy().replace('\\', "/");
            let mut config = self.read_config()?;
            config["customGames"] = json!([]);
            config["manifest"] = json!({
                "enable": false,
                "secondary": [{ "path": list, "enable": true }],
            });
            let reader = self.with_data_dir(self.data_dir.join("check-list"));
            fs::create_dir_all(reader.config_dir()).map_err(|e| e.to_string())?;
            reader.write_config(&config)?;
            let json = reader.run_json(&["--no-manifest-update", "manifest", "show", "--api"])?;
            let names: BTreeMap<String, IgnoredAny> = serde_json::from_str(&json)
                .map_err(|e| format!("Could not read Ludusavi's game list: {e}"))?;
            Ok(names.into_keys().collect())
        })
    }

    /// Games that were added or changed by hand, and their locations in the config file.
    pub fn custom_games(&self) -> Result<BTreeMap<String, Vec<String>>, String> {
        let config = self.read_config()?;
        let games = config["customGames"].as_array().into_iter().flatten();
        Ok(games
            .filter_map(|game| Some((game["name"].as_str()?.to_string(), custom_locations(game))))
            .collect())
    }

    fn known_locations(&self, name: &str) -> Result<Known, String> {
        let config = self.read_config()?;
        let mut games = config["customGames"].as_array().into_iter().flatten();
        let entry = games.find(|game| game["name"] == name);
        let custom = entry.map(custom_locations).unwrap_or_default();
        let overridden = entry.is_some_and(|game| game["integration"] == "override");

        let game = self.listed_paths(name)?;
        let listed = game.files.into_iter().chain(game.registry);
        Ok(Known {
            listed: listed
                .filter(|(path, about)| about.is_for_windows() && !custom.contains(path))
                .map(|(path, _)| path)
                .collect(),
            custom,
            overridden,
            install_folders: game.install_dir.into_keys().collect(),
        })
    }

    /// What Ludusavi finds in each location. It only reports on whole games, so this asks
    /// it about one made-up game per location, in a config file of their own.
    fn look_in(
        &self,
        name: &str,
        locations: &[String],
        install_folders: &[String],
    ) -> Result<Vec<ApiGame>, String> {
        if locations.is_empty() {
            return Ok(Vec::new());
        }
        let mut folders = install_folders.to_vec();
        folders.push(name.to_string());
        let label = |index: usize| format!("SaveShip location {index}");
        let games = locations.iter().enumerate().map(|(index, location)| {
            let location = std::slice::from_ref(location);
            custom_game(&label(index), "override", location, &folders)
        });

        let mut config = self.read_config()?;
        config["customGames"] = games.collect();
        config["manifest"] = json!({ "enable": false });
        let checker = self.with_data_dir(self.data_dir.join("check"));
        fs::create_dir_all(checker.config_dir()).map_err(|e| e.to_string())?;
        checker.write_config(&config)?;
        let mut output =
            checker.run_api(&["--no-manifest-update", "backup", "--preview", "--api"])?;
        let found = (0..locations.len()).map(|index| output.games.remove(&label(index)));
        Ok(found.map(Option::unwrap_or_default).collect())
    }

    /// One game as Ludusavi's game lists and the config file describe it together. Reading
    /// the lists takes about a second, so the answer is kept until one of them changes.
    fn listed_paths(&self, name: &str) -> Result<ListedPaths, String> {
        let key = || {
            let config = self.config_file();
            // The config file says which other game lists Ludusavi reads.
            let secondary = self
                .read_config()
                .map(|config| config["manifest"]["secondary"].clone());
            let others = secondary.ok().and_then(|lists| lists.as_array().cloned());
            let others = others.unwrap_or_default().into_iter();
            let paths = others.filter_map(|list| list["path"].as_str().map(PathBuf::from));
            let lists = [self.config_dir().join("manifest.yaml")]
                .into_iter()
                .chain(paths);
            let changed: Vec<_> = lists.map(|list| file_version(&list)).collect();
            (name.to_string(), config, changed)
        };
        self.listed_cache.get(key, || {
            let json = self.run_json(&["--no-manifest-update", "manifest", "show", "--api"])?;
            let mut list: BTreeMap<String, ListedPaths> = serde_json::from_str(&json)
                .map_err(|e| format!("Could not read Ludusavi's game list: {e}"))?;
            Ok(list.remove(name).unwrap_or_default())
        })
    }

    /// What Ludusavi makes of its config file. Starting Ludusavi takes a moment, so the
    /// answer is kept until the file's contents change.
    pub fn read_config(&self) -> Result<Value, String> {
        self.config_cache.get(
            || self.config_file(),
            || {
                let json = self.run_json(&["config", "show", "--api"])?;
                serde_json::from_str(&json)
                    .map_err(|e| format!("Could not read the configuration: {e}"))
            },
        )
    }

    /// The config file's contents, or `None` if there is none yet. It is small.
    fn config_file(&self) -> Option<Vec<u8>> {
        fs::read(self.config_dir().join("config.yaml")).ok()
    }

    pub fn write_config(&self, config: &Value) -> Result<(), String> {
        // The file is named .yaml, but every JSON document is also valid YAML.
        let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
        write_safely(&self.config_dir().join("config.yaml"), &text)
    }
}

/// An entry for the config file.
fn custom_game(
    name: &str,
    integration: &str,
    locations: &[String],
    install_folders: &[String],
) -> Value {
    let (registry, files): (Vec<&String>, Vec<&String>) = locations
        .iter()
        .partition(|location| is_registry_key(location));
    json!({
        "name": name,
        "integration": integration,
        "files": files,
        "registry": registry,
        "installDir": install_folders,
    })
}

fn custom_locations(game: &Value) -> Vec<String> {
    let list = |field: &str| game[field].as_array().into_iter().flatten();
    let all = list("files").chain(list("registry"));
    all.filter_map(Value::as_str).map(String::from).collect()
}

/// When a file was last changed, and its size. `None` if it isn't there.
fn file_version(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Puts what the user entered in Ludusavi's format, without blanks and repeats.
fn tidy_up(locations: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::from([String::new()]);
    let mut tidy: Vec<String> = locations.iter().map(|text| from_user(text)).collect();
    // `insert` returns false for something that is already in the set.
    tidy.retain(|location| seen.insert(location.to_lowercase()));
    tidy
}

/// True if a save location and a folder have files in common.
pub fn overlaps(location: &str, folder: &Path) -> bool {
    crate::locations::outer_folder(location).is_some_and(|outer| overlap(&outer, folder))
}

/// Windows ignores upper and lower case in paths, so compare them in lower case.
pub fn contains(outer: &Path, inner: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(inner).starts_with(lower(outer))
}

/// True if the folders are the same, or one is inside the other.
pub fn overlap(a: &Path, b: &Path) -> bool {
    contains(a, b) || contains(b, a)
}

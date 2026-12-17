//! Games and save folders added by hand. They are stored in SaveShip's own copy of
//! Ludusavi's config file, under `customGames`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::ludusavi::{Ludusavi, write_safely};

impl Ludusavi {
    /// Adds a save folder (or file) to a game. `too_broad` lists folders such as
    /// Documents, which would drag in far more than one game's saves.
    pub fn add_game(&self, name: &str, path: &str, too_broad: &[PathBuf]) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        let name = name.trim();
        let path = Path::new(path.trim());
        if name.is_empty() {
            return Err("Enter the game's name.".into());
        }
        if !path.is_absolute() || !path.exists() {
            return Err("That save folder doesn't exist.".into());
        }
        if path.parent().is_none() || too_broad.iter().any(|broad| contains(path, broad)) {
            return Err(
                "That folder holds more than one game's saves. Choose the game's own folder."
                    .into(),
            );
        }
        if self
            .backup_folder()
            .is_ok_and(|backups| overlap(path, &backups))
        {
            return Err(
                "That folder overlaps your backup folder. Choose the game's own folder.".into(),
            );
        }

        let pattern = json!(to_pattern(path));
        self.edit_custom_games(|games| {
            let index = games.iter().position(|game| game["name"] == name);
            let index = index.unwrap_or_else(|| {
                // "extend" adds to whatever Ludusavi already knows about the game.
                games.push(json!({ "name": name, "integration": "extend", "files": [] }));
                games.len() - 1
            });
            if let Some(files) = games[index]["files"].as_array_mut()
                && !files.contains(&pattern)
            {
                files.push(pattern);
            }
        })?;
        self.rescan_game(name)
    }

    /// Stops including a folder that was added by hand. Saves and backups stay put.
    pub fn remove_added_path(&self, name: &str, path: &str) -> Result<(), String> {
        let _busy = self.one_at_a_time();
        let pattern = json!(to_pattern(Path::new(path)));
        self.edit_custom_games(|games| {
            for game in games.iter_mut().filter(|game| game["name"] == name) {
                if let Some(files) = game["files"].as_array_mut() {
                    files.retain(|file| *file != pattern);
                }
            }
            games.retain(|game| {
                let files = game["files"].as_array();
                files.is_some_and(|files| !files.is_empty())
            });
        })?;
        // Ludusavi reports an error for a game it no longer knows. That is expected here.
        let _ = self.rescan_game(name);
        Ok(())
    }

    /// Game names and the folders that were added to them.
    pub fn added_games(&self) -> Result<BTreeMap<String, Vec<String>>, String> {
        let config = self.read_config()?;
        let mut added = BTreeMap::new();
        for game in config["customGames"].as_array().into_iter().flatten() {
            if let (Some(name), Some(files)) = (game["name"].as_str(), game["files"].as_array()) {
                let paths: Vec<String> = files
                    .iter()
                    .filter_map(Value::as_str)
                    .map(from_pattern)
                    .collect();
                added.insert(name.to_string(), paths);
            }
        }
        Ok(added)
    }

    fn read_config(&self) -> Result<Value, String> {
        let json = self.run_json(&["config", "show", "--api"])?;
        serde_json::from_str(&json).map_err(|e| format!("Could not read the configuration: {e}"))
    }

    /// Reads the config, lets `edit` change the custom games, and writes it back.
    fn edit_custom_games(&self, edit: impl FnOnce(&mut Vec<Value>)) -> Result<(), String> {
        let mut config = self.read_config()?;
        let games = config["customGames"]
            .as_array_mut()
            .ok_or("Could not read the list of added games.")?;
        edit(games);
        // The file is named .yaml, but every JSON document is also valid YAML.
        let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
        write_safely(&self.config_dir().join("config.yaml"), &text)
    }
}

/// Ludusavi treats `[` and `]` as wildcards, so real brackets have to be escaped.
/// Without this, a folder like `[Demo] Saves` would silently match nothing.
fn to_pattern(path: &Path) -> String {
    let mut pattern = String::new();
    for char in path.to_string_lossy().replace('\\', "/").chars() {
        match char {
            '[' => pattern.push_str("[[]"),
            ']' => pattern.push_str("[]]"),
            other => pattern.push(other),
        }
    }
    pattern.trim_end_matches('/').to_string()
}

fn from_pattern(pattern: &str) -> String {
    pattern
        .replace("[[]", "\u{1}")
        .replace("[]]", "]")
        .replace('\u{1}', "[")
        .replace('/', "\\")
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

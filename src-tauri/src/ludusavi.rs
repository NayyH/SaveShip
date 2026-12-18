//! Runs the bundled `ludusavi.exe` and turns its JSON into Rust types.
//!
//! This file only does the talking. What SaveShip does with it lives next door:
//! `library.rs` (scanning), `backups.rs` (backup and restore), `custom_games.rs`,
//! `settings.rs`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use serde::Deserialize;
use serde_json::Value;

use crate::custom_games::{ListedPaths, ListsKey};
use crate::remembered::Remembered;
use crate::unlisted_saves::OtherPlaces;

// ---------- What we read from Ludusavi ----------
// Ludusavi leaves fields out when they are false or empty. `#[serde(default)]` on a
// struct fills in the missing ones (false, 0, empty list) instead of failing.

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ApiOutput {
    pub games: BTreeMap<String, ApiGame>,
    pub errors: ApiErrors,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ApiErrors {
    pub some_games_failed: bool,
    pub unknown_games: Vec<String>,
}

/// One game in the output of `backup`, `restore` or `backups`.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ApiGame {
    pub change: Change,
    pub files: BTreeMap<String, ApiItem>,
    pub registry: BTreeMap<String, ApiItem>,
    pub backup_path: PathBuf,
    pub backups: Vec<ApiBackup>,
}

/// A save file or a registry key.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ApiItem {
    pub change: Change,
    pub bytes: u64,
    pub failed: bool,
    pub ignored: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ApiBackup {
    pub name: String,
    pub when: String,
    pub comment: Option<String>,
    pub locked: bool,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Debug)]
pub enum Change {
    New,
    Different,
    Removed,
    Same,
    /// Also used for any word a future Ludusavi version might add.
    #[default]
    #[serde(other)]
    Unknown,
}

impl ApiGame {
    /// Files and registry keys together.
    pub fn items(&self) -> impl Iterator<Item = (&String, &ApiItem)> {
        self.files.iter().chain(self.registry.iter())
    }

    pub fn has_failures(&self) -> bool {
        self.items().any(|(_, item)| item.failed)
    }
}

// ---------- Running Ludusavi ----------

pub struct Ludusavi {
    exe: PathBuf,
    /// SaveShip's own data folder. Ludusavi's config lives in a subfolder of it,
    /// so a separately installed Ludusavi is never touched.
    pub data_dir: PathBuf,
    /// Where else to look for saves.
    pub places: OtherPlaces,
    busy: Mutex<()>,
    editing_settings: Mutex<()>,
    editing_config: Mutex<()>,
    /// What `config show` printed, kept while the config file stays the same.
    pub config_cache: Remembered<Option<Vec<u8>>, Value>,
    /// One game from Ludusavi's game lists, kept while the lists and the config stay the same.
    pub listed_cache: Remembered<ListsKey, ListedPaths>,
    /// How many full scans have finished, so others can notice a new one.
    scans: AtomicU64,
    /// When SaveShip itself last wrote saves, in a restore.
    own_changes: Mutex<Option<Instant>>,
}

impl Ludusavi {
    pub fn new(exe: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            exe,
            data_dir,
            places: OtherPlaces::default(),
            busy: Mutex::new(()),
            editing_settings: Mutex::new(()),
            editing_config: Mutex::new(()),
            config_cache: Remembered::new(),
            listed_cache: Remembered::new(),
            scans: AtomicU64::new(0),
            own_changes: Mutex::new(None),
        }
    }

    pub fn scans(&self) -> u64 {
        self.scans.load(Ordering::Relaxed)
    }

    pub fn count_scan(&self) {
        self.scans.fetch_add(1, Ordering::Relaxed);
    }

    pub fn note_own_changes(&self) {
        *self.own_changes.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    pub fn own_changes(&self) -> Option<Instant> {
        *self.own_changes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The same Ludusavi, but with its config file somewhere else.
    pub fn with_data_dir(&self, data_dir: PathBuf) -> Self {
        Self::new(self.exe.clone(), data_dir)
    }

    pub fn config_dir(&self) -> PathBuf {
        self.data_dir.join("ludusavi")
    }

    /// Every public operation holds this until it returns, so that a scan or a backup
    /// can never run in the middle of a restore.
    pub fn one_at_a_time(&self) -> MutexGuard<'_, ()> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Settings have their own lock, so changing one never has to wait for a scan.
    pub fn editing_settings(&self) -> MutexGuard<'_, ()> {
        self.editing_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Hold this while reading the config file, changing it and writing it back, so two
    /// changes at once can't undo each other. Unlike `one_at_a_time`, it never has to wait
    /// for a scan or a backup.
    pub fn editing_config(&self) -> MutexGuard<'_, ()> {
        self.editing_config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Runs a command that prints game information.
    pub fn run_api(&self, args: &[&str]) -> Result<ApiOutput, String> {
        // The `?` after a call means "if this failed, stop and return the error".
        let json = self.run_json(args)?;
        serde_json::from_str(&json).map_err(|e| format!("Could not read Ludusavi's answer: {e}"))
    }

    /// Runs a command and returns the JSON text it printed.
    pub fn run_json(&self, args: &[&str]) -> Result<String, String> {
        let (_, stdout, stderr) = self.run(args)?;
        // Ludusavi can exit with an error code and still print useful JSON
        // (for example when one game failed), so only give up if there is none.
        if stdout.trim_start().starts_with('{') {
            Ok(stdout)
        } else {
            Err(format!("Ludusavi could not finish. {}", stderr.trim()))
        }
    }

    /// Runs a command that prints nothing when it works.
    pub fn run_quiet(&self, args: &[&str]) -> Result<(), String> {
        let (succeeded, _, stderr) = self.run(args)?;
        if succeeded {
            Ok(())
        } else {
            Err(format!("Ludusavi could not finish. {}", stderr.trim()))
        }
    }

    /// Returns whether it succeeded, its output, and its error output.
    fn run(&self, args: &[&str]) -> Result<(bool, String, String), String> {
        let config_dir = self.config_dir();
        fs::create_dir_all(&config_dir)
            .map_err(|e| format!("Could not create {}: {e}", config_dir.display()))?;

        let mut command = Command::new(&self.exe);
        command
            .arg("--config")
            .arg(&config_dir)
            .args(args)
            .stdin(Stdio::null());
        hide_console_window(&mut command);

        let output = command
            .output()
            .map_err(|e| format!("Could not start Ludusavi: {e}"))?;
        Ok((
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

/// Stops a black console window from flashing up each time Ludusavi runs.
fn hide_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Writes a file in one step, so a crash halfway can't leave it half-written.
pub fn write_safely(path: &Path, text: &str) -> Result<(), String> {
    let partial = path.with_extension("part");
    fs::write(&partial, text)
        .and_then(|()| fs::rename(&partial, path))
        .map_err(|e| format!("Could not save {}: {e}", path.display()))
}

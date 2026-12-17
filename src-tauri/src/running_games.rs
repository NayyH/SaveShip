//! Works out which games are running, from the folders their programs are in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::custom_games::contains;
use crate::find_programs::FoundPrograms;
use crate::library::GameFolders;

/// Folders that many programs have. Some obscure games use these names too, so on their
/// own they don't tell us anything.
pub const COMMON_FOLDERS: [&str; 14] = [
    "games",
    "game",
    "steam",
    "edge",
    "launcher",
    "portal",
    "binaries",
    "win64",
    "current",
    "content",
    "application",
    "client",
    "cargo",
    "debug",
];

/// The paths of all running programs.
pub struct Programs {
    system: System,
}

impl Programs {
    pub fn new() -> Result<Self, String> {
        let system = System::new().map_err(|e| e.to_string())?;
        Ok(Self { system })
    }

    pub fn running(&mut self) -> Vec<PathBuf> {
        self.with_ids().into_iter().map(|(_, path)| path).collect()
    }

    /// The same, with the number Windows gives each running program.
    pub fn with_ids(&mut self) -> Vec<(u32, PathBuf)> {
        // Only ask Windows for each program's path, and only once, so this stays cheap.
        let only_paths = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet);
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, only_paths);
        self.system
            .processes()
            .iter()
            .filter_map(|(id, process)| Some((id.as_u32(), process.exe()?.to_path_buf())))
            .collect()
    }
}

/// Everything needed to tell which game a program belongs to.
pub struct GameMatcher<'a> {
    /// Folder names from Ludusavi's game list.
    pub folders: &'a GameFolders,
    /// Games that have saves on this PC.
    pub library: &'a BTreeSet<String>,
    /// Programs chosen by hand.
    pub programs: &'a BTreeMap<String, PathBuf>,
    /// Where games were found by SaveShip.
    pub found: &'a FoundPrograms,
}

impl GameMatcher<'_> {
    pub fn games(&self, running: &[PathBuf]) -> BTreeSet<String> {
        let own_names = self
            .library
            .iter()
            .map(|name| (simplify(Path::new(name)), name))
            .collect();
        running
            .iter()
            .flat_map(|program| self.games_of(program, &own_names))
            .collect()
    }

    fn games_of(&self, program: &Path, own_names: &BTreeMap<String, &String>) -> Vec<String> {
        // A choice made by hand always wins.
        let chosen: Vec<String> = self
            .programs
            .iter()
            .filter(|(_, path)| same_path(path, program))
            .map(|(name, _)| name.clone())
            .collect();
        if !chosen.is_empty() {
            return chosen;
        }
        let found: Vec<String> = self
            .found
            .iter()
            .filter(|(_, game)| contains(&game.folder, program))
            .map(|(name, _)| name.clone())
            .collect();
        if !found.is_empty() {
            return found;
        }

        let folders: Vec<String> = program
            .parent()
            .into_iter()
            .flat_map(Path::components)
            .filter(|part| matches!(part, Component::Normal(_)))
            .map(|part| simplify(part.as_ref()))
            .collect();
        if folders.first().is_some_and(|first| first == "windows") {
            return Vec::new(); // Windows itself.
        }

        // Prefer games that are known to have saves here.
        for folder in &folders {
            let listed = self.folders.get(folder).into_iter().flatten();
            let known: BTreeSet<&String> = listed
                .filter(|name| self.library.contains(*name))
                .chain(own_names.get(folder).copied())
                .collect();
            if !known.is_empty() {
                return known.into_iter().cloned().collect();
            }
        }
        // Otherwise it may be a new game that is about to make its first save.
        for folder in &folders {
            if folder.len() < 4 || COMMON_FOLDERS.contains(&folder.as_str()) {
                continue;
            }
            // A name shared by many games is too vague to act on.
            if let Some(names) = self.folders.get(folder)
                && names.len() <= 3
            {
                return names.iter().cloned().collect();
            }
        }
        Vec::new()
    }
}

/// Keeps only letters and digits, so "CONTROL Resonant" and "Control: Resonant" match.
pub fn simplify(name: &Path) -> String {
    name.to_string_lossy()
        .chars()
        .filter(|char| char.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find_programs::FoundProgram;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn games_for(program: &str) -> BTreeSet<String> {
        let folders = GameFolders::from([
            ("stellarblade".into(), set(&["Stellar Blade"])),
            ("windows".into(), set(&["Heaven Does Not Respond"])),
            ("current".into(), set(&["Current"])),
            ("newgame".into(), set(&["New Game"])),
            ("sequel".into(), set(&["Sequel", "Sequel (2020)"])),
            ("vague".into(), set(&["A", "B", "C", "D"])),
        ]);
        let programs = BTreeMap::from([("Odd One".into(), r"D:\Tools\odd.exe".into())]);
        let found = FoundProgram {
            folder: r"D:\app_77".into(),
            program: r"D:\app_77\bin\a.exe".into(),
            launcher: Default::default(),
        };
        let found = FoundPrograms::from([("Found One".into(), found)]);
        let matcher = GameMatcher {
            folders: &folders,
            library: &set(&["Stellar Blade", "Sequel", "My Own: Game"]),
            programs: &programs,
            found: &found,
        };
        matcher.games(&[program.into()])
    }

    #[test]
    fn recognizes_games_by_their_folder() {
        let blade = r"D:\Games\Stellar Blade\SB\Binaries\Win64\SB-Win64-Shipping.exe";
        assert_eq!(games_for(blade), set(&["Stellar Blade"]));
        assert_eq!(games_for(r"D:\My Own Game\run.exe"), set(&["My Own: Game"]));
        assert_eq!(games_for(r"C:\New-Game\x.exe"), set(&["New Game"]));
        // Two games share this folder name, but only one has saves here.
        assert_eq!(games_for(r"C:\Sequel\x.exe"), set(&["Sequel"]));
    }

    #[test]
    fn uses_programs_chosen_by_hand() {
        assert_eq!(games_for(r"d:\tools\ODD.exe"), set(&["Odd One"]));
    }

    #[test]
    fn uses_folders_found_before() {
        // Any program in the folder counts, in case the wrong one was picked as the game.
        assert_eq!(games_for(r"d:\APP_77\other.exe"), set(&["Found One"]));
        assert_eq!(games_for(r"D:\app_777\other.exe"), set(&[]));
    }

    #[test]
    fn ignores_everything_else() {
        for program in [
            r"C:\Windows\System32\svchost.exe",
            r"C:\Users\me\AppData\Local\Medal\current\Medal.exe",
            r"C:\Vague\x.exe",
            r"C:\Program Files\Stellar Blade Fan Tool\x.exe",
            r"C:\x.exe",
        ] {
            assert_eq!(games_for(program), set(&[]), "{program}");
        }
    }
}

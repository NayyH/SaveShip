//! Finds where the games in the library are installed, and which program each one starts.
//!
//! It asks Windows, Steam, Epic and the list of installed programs, then looks in the
//! folders games are usually in. Folders are matched with Ludusavi's game list.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::cloud_games::{Platforms, launcher_of, synced_by_steam};
use crate::library::GameFolders;
use crate::ludusavi::Ludusavi;
use crate::running_games::{COMMON_FOLDERS, simplify};

const FILE: &str = "found-programs.json";

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FoundProgram {
    /// Any program in here belongs to the game.
    pub folder: PathBuf,
    /// The one that looks most like the game itself.
    pub program: PathBuf,
    /// The platform it was installed with. Files from before version 1.5 don't have this.
    #[serde(default)]
    pub launcher: Platforms,
}

/// Each game's name, and what was found for it.
pub type FoundPrograms = BTreeMap<String, FoundProgram>;

impl Ludusavi {
    /// Looks for every game in the library, and remembers the result.
    pub fn find_programs(&self) -> Result<(), String> {
        let games = self.library()?.games;
        let wanted = Wanted::new(
            games.iter().map(|game| (&game.name, game.steam_id)),
            &self.game_folders()?,
        );
        let mut found = wanted.find(places());
        let synced = steam_folder().map_or_else(BTreeSet::new, |steam| synced_by_steam(&steam));
        let epic: Vec<PathBuf> = epic_games().into_iter().map(|game| game.folder).collect();
        for game in games {
            if let Some(found) = found.get_mut(&game.name) {
                let steam_synced = game.steam_id.is_some_and(|id| synced.contains(&id));
                found.launcher = launcher_of(&found.program, steam_synced, &epic);
            }
        }
        self.save_data(FILE, &found)
    }

    /// What was found last time, without programs that are gone by now.
    pub fn found_programs(&self) -> FoundPrograms {
        let mut found: FoundPrograms = self.load_data(FILE).unwrap_or_default();
        found.retain(|_, game| game.program.is_file());
        found
    }
}

// ---------- Matching folders with games ----------

/// A folder that may be a game's.
#[derive(Default)]
struct Place {
    folder: PathBuf,
    /// The game's name, if the source of this folder tells us.
    title: Option<String>,
    steam_id: Option<u32>,
    /// Set if the source also knows the program.
    program: Option<PathBuf>,
}

/// The games to look for, by everything that can identify them.
struct Wanted {
    by_name: BTreeMap<String, BTreeSet<String>>,
    by_steam_id: BTreeMap<u32, String>,
}

impl Wanted {
    fn new<'a>(
        games: impl Iterator<Item = (&'a String, Option<u32>)>,
        folders: &GameFolders,
    ) -> Self {
        let mut by_name: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut by_steam_id = BTreeMap::new();
        for (name, steam_id) in games {
            let own_name = simplify(Path::new(name));
            by_name.entry(own_name).or_default().insert(name.clone());
            if let Some(id) = steam_id {
                by_steam_id.insert(id, name.clone());
            }
        }
        let names: BTreeSet<String> = by_name.values().flatten().cloned().collect();
        for (folder, listed) in folders {
            let known: BTreeSet<String> = listed.intersection(&names).cloned().collect();
            if !known.is_empty() {
                by_name.entry(folder.clone()).or_default().extend(known);
            }
        }
        by_name.remove(""); // Names without any letters or digits.
        Self {
            by_name,
            by_steam_id,
        }
    }

    /// The first place with a program wins, so the most reliable places have to come first.
    fn find(&self, places: Vec<Place>) -> FoundPrograms {
        let mut found = FoundPrograms::new();
        for place in places {
            let mut games = self.games_at(&place);
            games.retain(|game| !found.contains_key(game));
            // Searching a folder takes a moment, so only do it for a game we still need.
            let Some(first) = games.first() else { continue };
            let program = place.program.or_else(|| best_program(&place.folder, first));
            let Some(program) = program.filter(|path| path.is_file()) else {
                continue;
            };
            for game in games {
                let folder = place.folder.clone();
                let program = program.clone();
                let launcher = Platforms::default(); // Filled in later.
                found.insert(
                    game,
                    FoundProgram {
                        folder,
                        program,
                        launcher,
                    },
                );
            }
        }
        found
    }

    fn games_at(&self, place: &Place) -> Vec<String> {
        if let Some(game) = place.steam_id.and_then(|id| self.by_steam_id.get(&id)) {
            return vec![game.clone()];
        }
        let folder = place.folder.file_name().unwrap_or_default();
        let folder = folder.to_string_lossy().into_owned();
        let too_common = COMMON_FOLDERS.contains(&simplify(Path::new(&folder)).as_str());
        let names = place.title.iter().chain((!too_common).then_some(&folder));
        for name in names {
            for name in [name.as_str(), without_version(name)] {
                if let Some(games) = self.by_name.get(&simplify(Path::new(name))) {
                    return games.iter().cloned().collect();
                }
            }
        }
        Vec::new()
    }
}

/// "Muse.Dash.v6.8.0" becomes "Muse.Dash".
fn without_version(name: &str) -> &str {
    let is_version = |(at, _): &(usize, char)| {
        let mut rest = name[*at..].chars();
        matches!(rest.next(), Some(' ' | '.' | '_' | '-' | '('))
            && matches!(rest.next(), Some('v' | 'V'))
            && rest.next().is_some_and(|char| char.is_ascii_digit())
    };
    match name.char_indices().find(is_version) {
        Some((at, _)) => &name[..at],
        None => name,
    }
}

// ---------- Picking the right program in a folder ----------

/// Programs that come with a game but aren't the game.
const HELPERS: [&str; 17] = [
    "unins",
    "setup",
    "install",
    "redist",
    "crash",
    "handler",
    "helper",
    "updat",
    "upload",
    "report",
    "subprocess",
    "browser",
    "createdump",
    "quicksfv",
    "artwork",
    "anticheat",
    "battleye",
];
/// Folders that only have helpers in them.
const HELPER_FOLDERS: [&str; 6] = [
    "plugins",
    "engine",
    "mods",
    "directx",
    "easyanticheat",
    "battleye",
];
/// How many folders deep to look.
const DEPTH: usize = 7;

fn best_program(folder: &Path, game: &str) -> Option<PathBuf> {
    let folder_name = folder.file_name()?.to_string_lossy();
    let names = [
        simplify(Path::new(without_version(&folder_name))),
        simplify(Path::new(game)),
    ];
    let mut programs = Vec::new();
    list_programs(folder, DEPTH, &mut programs);
    programs
        .into_iter()
        .filter_map(|(path, bytes)| {
            let name = simplify(Path::new(path.file_stem()?));
            // Unreal Engine games have a small starter, and the real game with this name.
            let real = name.strip_suffix("win64shipping");
            let short = real.unwrap_or(&name);
            let named = names
                .iter()
                .any(|game| short.len() > 3 && (game.starts_with(short) || short == game));
            let helper = !named && HELPERS.iter().any(|word| name.contains(word));
            let launcher = name.contains("launcher");
            // Tuples compare from left to right, so the first difference decides.
            (!helper).then_some(((real.is_some(), named, !launcher, bytes), path))
        })
        .max()
        .map(|(_, path)| path)
}

/// Collects the programs in a folder, with their sizes.
fn list_programs(folder: &Path, depth: usize, programs: &mut Vec<(PathBuf, u64)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            let name = simplify(Path::new(&entry.file_name()));
            let has_helpers = HELPER_FOLDERS.contains(&name.as_str()) || name.contains("redist");
            if depth > 0 && !has_helpers {
                list_programs(&path, depth - 1, programs);
            }
        } else if path
            .extension()
            .is_some_and(|end| end.eq_ignore_ascii_case("exe"))
        {
            programs.push((path, entry.metadata().map_or(0, |meta| meta.len())));
        }
    }
}

// ---------- Where to look ----------

/// All folders that may have a game, the most reliable ones first.
fn places() -> Vec<Place> {
    let mut places = games_windows_knows();
    let steam_libraries = steam_libraries();
    for library in &steam_libraries {
        places.extend(steam_games(library));
    }
    places.extend(epic_games());
    places.extend(installed_programs());

    let mut parents: Vec<PathBuf> = steam_libraries
        .iter()
        .map(|library| library.join("steamapps").join("common"))
        .collect();
    parents.extend(drives().iter().flat_map(|drive| usual_folders(drive)));
    for parent in parents {
        let entries = fs::read_dir(parent).into_iter().flatten().flatten();
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        places.extend(folders.map(|entry| Place {
            folder: entry.path(),
            ..Place::default()
        }));
    }
    places
}

fn drives() -> Vec<PathBuf> {
    ('A'..='Z')
        .map(|letter| PathBuf::from(format!(r"{letter}:\")))
        .filter(|drive| drive.is_dir())
        .collect()
}

fn usual_folders(drive: &Path) -> Vec<PathBuf> {
    let folders = [
        "",
        "Games",
        "Program Files",
        "Program Files (x86)",
        r"SteamLibrary\steamapps\common",
        r"Steam\steamapps\common",
        "Epic Games",
        r"Program Files\Epic Games",
        "GOG Games",
        r"Program Files (x86)\GOG Galaxy\Games",
        r"Program Files\EA Games",
        r"Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games",
        "XboxGames",
    ];
    folders.iter().map(|folder| drive.join(folder)).collect()
}

/// Windows remembers which programs it has seen running as a game, for its Game Bar.
fn games_windows_knows() -> Vec<Place> {
    let mut places = Vec::new();
    for key in subkeys(CURRENT_USER, r"System\GameConfigStore\Children") {
        let Ok(program) = key.get_string("MatchedExeFullPath") else {
            continue;
        };
        let program = PathBuf::from(program);
        // The game's name can be on any folder around the program.
        let mut around: Vec<&Path> = program.ancestors().skip(1).collect();
        around.reverse();
        let named =
            |folder: &&Path| matches!(folder.components().next_back(), Some(Component::Normal(_)));
        places.extend(around.into_iter().filter(named).map(|folder| Place {
            folder: folder.to_path_buf(),
            program: Some(program.clone()),
            ..Place::default()
        }));
    }
    places
}

/// Where Steam is, or `None` if it isn't installed.
fn steam_folder() -> Option<PathBuf> {
    let key = CURRENT_USER.open(r"Software\Valve\Steam").ok()?;
    let folder = key.get_string("SteamPath").ok()?;
    // Steam writes this path with the wrong slashes.
    Some(PathBuf::from(folder.replace('/', r"\")))
}

fn steam_libraries() -> Vec<PathBuf> {
    let Some(steam) = steam_folder() else {
        return Vec::new();
    };
    let list = fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf"));
    let mut libraries: Vec<PathBuf> = steam_values(&list.unwrap_or_default(), "path")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if libraries.is_empty() {
        libraries.push(steam);
    }
    libraries
}

/// Steam has one small file for each installed game.
fn steam_games(library: &Path) -> Vec<Place> {
    let folder = library.join("steamapps");
    let mut games = Vec::new();
    for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let value = |key| steam_values(&text, key).into_iter().next();
        if let Some(install_dir) = value("installdir") {
            games.push(Place {
                folder: folder.join("common").join(install_dir),
                title: value("name"),
                steam_id: value("appid").and_then(|id| id.parse().ok()),
                program: None,
            });
        }
    }
    games
}

/// Reads lines like `"path"  "C:\\Games"` from Steam's own text format.
fn steam_values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('"').collect();
            let found = parts.get(1)?.eq_ignore_ascii_case(key);
            let value = parts.get(3)?;
            found.then(|| value.replace(r"\\", r"\"))
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicGame {
    display_name: String,
    install_location: PathBuf,
}

fn epic_games() -> Vec<Place> {
    let data = env::var_os("ProgramData").map(PathBuf::from);
    let folder = data
        .unwrap_or_default()
        .join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let mut games = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let text = fs::read_to_string(entry.path()).unwrap_or_default();
        if let Ok(game) = serde_json::from_str::<EpicGame>(&text)
            && game.install_location.is_absolute()
        {
            games.push(Place {
                folder: game.install_location,
                title: Some(game.display_name),
                ..Place::default()
            });
        }
    }
    games
}

/// The list Windows shows under "Installed apps". Most launchers add their games to it.
fn installed_programs() -> Vec<Place> {
    let list = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let list_32_bit = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut places = Vec::new();
    for (root, path) in [
        (LOCAL_MACHINE, list),
        (LOCAL_MACHINE, list_32_bit),
        (CURRENT_USER, list),
    ] {
        for key in subkeys(root, path) {
            let folder = key.get_string("InstallLocation").unwrap_or_default();
            let folder = PathBuf::from(folder.trim().trim_matches('"'));
            // A whole drive can't be one game.
            if folder.is_absolute() && folder.parent().is_some() {
                places.push(Place {
                    folder,
                    title: key.get_string("DisplayName").ok(),
                    ..Place::default()
                });
            }
        }
    }
    places
}

/// Opens every key inside a registry key. Keys that can't be read are left out.
fn subkeys(root: &Key, path: &str) -> Vec<Key> {
    let Ok(key) = root.open(path) else {
        return Vec::new();
    };
    let names: Vec<String> = key.keys().into_iter().flatten().collect();
    names
        .iter()
        .filter_map(|name| key.open(name).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp folder that is deleted at the end of the test.
    struct Temp(PathBuf);

    impl Temp {
        fn new(test: &str) -> Self {
            let id = std::process::id();
            Self(env::temp_dir().join(format!("saveship-find-{id}-{test}")))
        }

        fn write(&self, file: &str, bytes: usize) -> PathBuf {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![0; bytes]).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn at(folder: PathBuf) -> Place {
        Place {
            folder,
            ..Place::default()
        }
    }

    fn find(games: &[(&str, Option<u32>)], places: Vec<Place>) -> FoundPrograms {
        let games: Vec<(String, Option<u32>)> = games
            .iter()
            .map(|(name, id)| (name.to_string(), *id))
            .collect();
        let listed = BTreeSet::from(["Blade: Deluxe".to_string()]);
        let folders = GameFolders::from([("bladeinstall".into(), listed)]);
        Wanted::new(games.iter().map(|(name, id)| (name, *id)), &folders).find(places)
    }

    #[test]
    fn picks_the_game_and_not_its_helpers() {
        let temp = Temp::new("pick");
        // Like real Unreal, Unity and other games.
        let unreal = temp.write(r"Blade\SB\Binaries\Win64\SB-Win64-Shipping.exe", 50);
        temp.write(r"Blade\Blade.exe", 5);
        temp.write(r"Blade\Engine\Binaries\CrashReportClient.exe", 90);
        temp.write(r"Blade\SB\Content\~mods\Blade_Mod.exe", 90);
        assert_eq!(best_program(&temp.0.join("Blade"), "Blade"), Some(unreal));

        let unity = temp.write(r"Muse.Dash.v6.8.0\game\MuseDash.exe", 5);
        temp.write(r"Muse.Dash.v6.8.0\game\UnityCrashHandler64.exe", 90);
        temp.write(r"Muse.Dash.v6.8.0\game\Other.exe", 90);
        let folder = temp.0.join("Muse.Dash.v6.8.0");
        assert_eq!(best_program(&folder, "Muse Dash"), Some(unity));

        let short = temp.write(r"Resident Evil 4\re4.exe", 50);
        temp.write(r"Resident Evil 4\CrashReport.exe", 90);
        temp.write(r"Resident Evil 4\unins000.exe", 90);
        let folder = temp.0.join("Resident Evil 4");
        assert_eq!(best_program(&folder, "Resident Evil 4"), Some(short));

        let crash = temp.write(r"Crash Racing\CrashRacing.exe", 5);
        let folder = temp.0.join("Crash Racing");
        assert_eq!(best_program(&folder, "Crash Racing"), Some(crash));

        temp.write(r"Only Helpers\unins000.exe", 5);
        assert_eq!(best_program(&temp.0.join("Only Helpers"), "Only"), None);
    }

    #[test]
    fn matches_folders_with_games() {
        let temp = Temp::new("match");
        let dash = temp.write(r"Muse.Dash.v6.8.0\MuseDash.exe", 5);
        let blade = temp.write(r"Blade-Install\b.exe", 5);
        let odd = temp.write(r"app_77\odd.exe", 5);
        let titled = temp.write(r"xyz\t.exe", 5);
        temp.write(r"Unknown Game\u.exe", 5);
        temp.write(r"Games\g.exe", 5);

        let mut by_id = at(temp.0.join("app_77"));
        by_id.steam_id = Some(77);
        let mut by_title = at(temp.0.join("xyz"));
        by_title.title = Some("Titled!".into());
        let mut places = vec![by_id, by_title];
        for folder in ["Muse.Dash.v6.8.0", "Blade-Install", "Unknown Game", "Games"] {
            places.push(at(temp.0.join(folder)));
        }
        let games = [
            ("Muse Dash", None),
            ("Blade: Deluxe", None),
            ("Odd One", Some(77)),
            ("Titled", None),
            ("Games", None),
            ("Not Installed", None),
        ];
        let found = find(&games, places);
        let programs: Vec<(&str, &PathBuf)> = found
            .iter()
            .map(|(name, game)| (name.as_str(), &game.program))
            .collect();
        let expected = [
            ("Blade: Deluxe", &blade),
            ("Muse Dash", &dash),
            ("Odd One", &odd),
            ("Titled", &titled),
        ];
        assert_eq!(programs, expected);
    }

    #[test]
    fn the_first_place_wins_unless_it_is_empty() {
        let temp = Temp::new("first");
        fs::create_dir_all(temp.0.join(r"a\Quest")).unwrap();
        let second = temp.write(r"b\Quest\quest.exe", 5);
        temp.write(r"c\Quest\quest.exe", 5);
        let places = ["a", "b", "c"].map(|folder| at(temp.0.join(folder).join("Quest")));
        let found = find(&[("Quest", None)], places.into());
        assert_eq!(found["Quest"].program, second);
    }

    #[test]
    fn reads_steams_files() {
        let text = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\My Games\"\n\t\t\"label\"\t\t\"\"\n\t}\n}";
        assert_eq!(steam_values(text, "path"), [r"D:\My Games"]);
        assert_eq!(steam_values(text, "label"), [""]);
    }

    /// Shows what would be found on this PC, and changes nothing. Put names in `GAMES`, with
    /// `;` between them, and run `cargo test finds_games_on_this_pc -- --ignored --nocapture`.
    /// Steam's ID can follow a name, like `Portal 2=620`.
    #[test]
    #[ignore]
    fn finds_games_on_this_pc() {
        let names = env::var("GAMES").unwrap_or_default();
        let games: Vec<(&str, Option<u32>)> = names
            .split(';')
            .map(|game| match game.split_once('=') {
                Some((name, id)) => (name, id.parse().ok()),
                None => (game, None),
            })
            .collect();
        let synced = synced_by_steam(&steam_folder().unwrap_or_default());
        for (name, game) in find(&games, places()) {
            let id = games.iter().find(|game| game.0 == name).and_then(|g| g.1);
            let steam_synced = id.is_some_and(|id| synced.contains(&id));
            let launcher = launcher_of(&game.program, steam_synced, &[]);
            println!("{name}: {} {launcher:?}", game.program.display());
        }
    }
}

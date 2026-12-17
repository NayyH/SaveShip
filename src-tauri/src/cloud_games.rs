//! The setting "Do not back up games with cloud support on these platforms".
//!
//! Ludusavi has this setting too (`backup.filter.cloud`), but with it on, those games
//! vanish from scans, and a game that already has a backup is still backed up. So its own
//! filter stays off, and SaveShip decides by itself. Restoring never looks at this file, so
//! it can't be affected.
//!
//! A game is only left out if both of these are true:
//! 1. Ludusavi's game list says the platform keeps this game's saves in its cloud.
//! 2. This copy was installed with that platform, judging by its folder. The same game from
//!    somewhere else has no cloud saves. For Steam, there must also be proof that it synced.
//!
//! When in doubt, a game is backed up. A backup too many does no harm.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::custom_games::contains;
use crate::library::GameList;
use crate::ludusavi::Ludusavi;

/// The names are the ones Ludusavi uses in its game list. Origin is now the EA app, and
/// Uplay is Ubisoft Connect.
#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Platforms {
    pub epic: bool,
    pub gog: bool,
    pub origin: bool,
    pub steam: bool,
    pub uplay: bool,
}

impl Platforms {
    /// Only the platforms that are in both.
    fn in_both(self, other: Self) -> Self {
        Self {
            epic: self.epic && other.epic,
            gog: self.gog && other.gog,
            origin: self.origin && other.origin,
            steam: self.steam && other.steam,
            uplay: self.uplay && other.uplay,
        }
    }
}

impl Ludusavi {
    /// Games that are only backed up when asked for by name: those the user excluded, and
    /// those the cloud setting skips.
    pub fn left_out_games(&self) -> BTreeSet<String> {
        let mut games = self.skipped_cloud_games();
        if let Ok(settings) = self.settings() {
            games.extend(settings.excluded_games);
        }
        games
    }

    pub fn skipped_cloud_games(&self) -> BTreeSet<String> {
        // If something can't be read, skip nothing.
        self.find_skipped_cloud_games().unwrap_or_default()
    }

    fn find_skipped_cloud_games(&self) -> Result<BTreeSet<String>, String> {
        let settings = self.settings()?;
        if !settings.skip_cloud_games || settings.cloud_platforms == Platforms::default() {
            return Ok(BTreeSet::new());
        }
        let mut games = self.read_game_list("cloud-games.json", pick_cloud_games)?;
        let found = self.found_programs();
        games.retain(|name, listed| {
            let Some(installed) = found.get(name) else {
                return false; // We don't know where this copy came from.
            };
            // A program chosen by hand may be a different copy than the one we found.
            let chosen = settings.programs.get(name);
            let same_copy = chosen.is_none_or(|program| contains(&installed.folder, program));
            let synced = listed
                .in_both(installed.launcher)
                .in_both(settings.cloud_platforms);
            same_copy && synced != Platforms::default()
        });
        // Like Ludusavi, keep backing up games whose save locations were changed by hand.
        // The cloud probably doesn't cover those.
        for name in self.custom_games()?.keys() {
            games.remove(name);
        }
        // Nor saves from a copy that isn't from Steam.
        for name in self.emulator_games().into_keys() {
            games.remove(&name);
        }
        Ok(games.into_keys().collect())
    }
}

/// Which platform installed this program, judging by its folder. Only says Steam if Steam
/// also synced the game's saves before, so not if its cloud is turned off.
pub fn launcher_of(program: &Path, steam_synced: bool, epic_games: &[PathBuf]) -> Platforms {
    let inside = |folder: &str| {
        let mut parts = program.components();
        parts.any(|part| part.as_os_str().eq_ignore_ascii_case(folder))
    };
    Platforms {
        epic: inside("Epic Games") || epic_games.iter().any(|game| contains(game, program)),
        gog: inside("GOG Galaxy"),
        origin: inside("EA Games") || inside("Origin Games"),
        steam: inside("steamapps") && steam_synced,
        uplay: inside("Ubisoft Game Launcher"),
    }
}

/// The IDs of games with saves that Steam synced. For each of those, Steam keeps a list of
/// the files in `userdata\<user>\<game>\remotecache.vdf`.
pub fn synced_by_steam(steam: &Path) -> BTreeSet<u32> {
    let folders_in = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten();
    folders_in(steam.join("userdata"))
        .flat_map(|user| folders_in(user.path()))
        .filter_map(|game| {
            let id = game.file_name().to_str()?.parse().ok()?;
            let list = fs::read_to_string(game.path().join("remotecache.vdf")).ok()?;
            // Every file in the list has this line.
            list.contains("\"syncstate\"").then_some(id)
        })
        .collect()
}

fn pick_cloud_games(list: GameList) -> BTreeMap<String, Platforms> {
    list.into_iter()
        .filter(|(_, game)| game.cloud != Platforms::default())
        .map(|(name, game)| (name, game.cloud))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher(program: &str, steam_synced: bool) -> Platforms {
        launcher_of(
            Path::new(program),
            steam_synced,
            &[r"E:\My Epic\Quest".into()],
        )
    }

    #[test]
    fn knows_the_platform_by_the_folder() {
        let none = Platforms::default();
        let steam = r"D:\SteamLibrary\SteamApps\common\Quest\quest.exe";
        assert_eq!(
            launcher(steam, true),
            Platforms {
                steam: true,
                ..none
            }
        );
        assert_eq!(launcher(steam, false), none, "Steam never synced it");
        assert_eq!(launcher(r"D:\Games\Quest\quest.exe", true), none);

        let epic = Platforms { epic: true, ..none };
        let default = r"C:\Program Files\Epic Games\Quest\quest.exe";
        assert_eq!(launcher(default, false), epic);
        assert_eq!(launcher(r"e:\my epic\quest\bin\q.exe", false), epic);
        assert_eq!(launcher(r"E:\My Epic\Quest 2\q.exe", false), none);

        let gog = r"C:\Program Files (x86)\GOG Galaxy\Games\Quest\q.exe";
        assert_eq!(launcher(gog, false), Platforms { gog: true, ..none });
        // Games in here may come from an installer that doesn't sync anything.
        assert_eq!(launcher(r"C:\GOG Games\Quest\q.exe", false), none);
        let ea = r"C:\Program Files\EA Games\Quest\q.exe";
        assert_eq!(
            launcher(ea, false),
            Platforms {
                origin: true,
                ..none
            }
        );
        let ubisoft = r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Q\q.exe";
        assert_eq!(
            launcher(ubisoft, false),
            Platforms {
                uplay: true,
                ..none
            }
        );
    }

    #[test]
    fn reads_what_steam_synced() {
        let id = std::process::id();
        let steam = std::env::temp_dir().join(format!("saveship-steam-{id}"));
        let user = steam.join("userdata").join("123");
        let write = |game: &str, text: &str| {
            fs::create_dir_all(user.join(game)).unwrap();
            fs::write(user.join(game).join("remotecache.vdf"), text).unwrap();
        };
        write(
            "620",
            "\"620\"\n{\n\t\"a.sav\"\n\t{\n\t\t\"syncstate\"\t\t\"1\"\n\t}\n}",
        );
        write("70", "\"70\"\n{\n\t\"ChangeNumber\"\t\t\"0\"\n}");
        write("config", "\"syncstate\"");
        fs::create_dir_all(user.join("80")).unwrap();

        let synced = synced_by_steam(&steam);
        fs::remove_dir_all(&steam).unwrap();
        assert_eq!(synced, BTreeSet::from([620]));
        assert!(synced_by_steam(&steam).is_empty());
    }
}

//! The setting "Do not back up games with cloud support on these platforms".
//!
//! Ludusavi has this setting too (`backup.filter.cloud`), but with it on, those games
//! vanish from scans, and a game that already has a backup is still backed up. So its own
//! filter stays off, and SaveShip decides by itself, using the cloud information in
//! Ludusavi's game list. Restoring never looks at this file, so it can't be affected.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::library::GameList;
use crate::ludusavi::Ludusavi;

/// The names are the ones Ludusavi uses in its game list. Origin is now the EA app, and
/// Uplay is Ubisoft Connect.
#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq)]
#[serde(default)]
pub struct Platforms {
    pub epic: bool,
    pub gog: bool,
    pub origin: bool,
    pub steam: bool,
    pub uplay: bool,
}

impl Platforms {
    fn overlap(self, other: Self) -> bool {
        (self.epic && other.epic)
            || (self.gog && other.gog)
            || (self.origin && other.origin)
            || (self.steam && other.steam)
            || (self.uplay && other.uplay)
    }
}

impl Ludusavi {
    /// Games that are only backed up when asked for by name.
    pub fn skipped_cloud_games(&self) -> BTreeSet<String> {
        // If something can't be read, skip nothing. A backup too many does no harm.
        self.find_skipped_cloud_games().unwrap_or_default()
    }

    fn find_skipped_cloud_games(&self) -> Result<BTreeSet<String>, String> {
        let settings = self.settings()?;
        if !settings.skip_cloud_games || settings.cloud_platforms == Platforms::default() {
            return Ok(BTreeSet::new());
        }
        let mut games = self.read_game_list("cloud-games.json", pick_cloud_games)?;
        games.retain(|_, platforms| platforms.overlap(settings.cloud_platforms));
        // Like Ludusavi, keep backing up games with a folder added by hand. The cloud
        // probably doesn't cover that folder.
        for name in self.added_games()?.keys() {
            games.remove(name);
        }
        Ok(games.into_keys().collect())
    }
}

fn pick_cloud_games(list: GameList) -> BTreeMap<String, Platforms> {
    list.into_iter()
        .filter(|(_, game)| game.cloud != Platforms::default())
        .map(|(name, game)| (name, game.cloud))
        .collect()
}

//! Turns a long list of save files into the few folders worth showing on a game's page.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ludusavi::{ApiGame, Change};

/// Stops looking after this many files, so a huge folder can't make the page slow.
const MOST_FILES: usize = 20_000;

/// When anything in a save folder (or a save file) last changed, in milliseconds since
/// 1970. Links and junctions aren't followed. `None` for an empty or missing folder.
pub fn last_changed(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.is_file() {
        return millis(meta.modified().ok()?);
    }
    let mut newest = None;
    let mut left = MOST_FILES;
    if meta.is_dir() {
        newest_in(path, &mut newest, &mut left);
    }
    newest
}

fn newest_in(folder: &Path, newest: &mut Option<u64>, left: &mut usize) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            newest_in(&entry.path(), newest, left);
        } else if kind.is_file() {
            let time = entry.metadata().ok().and_then(|meta| meta.modified().ok());
            if let Some(time) = time.and_then(millis) {
                *newest = Some(newest.map_or(time, |newest| newest.max(time)));
            }
        }
    }
}

fn millis(time: SystemTime) -> Option<u64> {
    let since_1970 = time.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since_1970.as_millis()).ok()
}

/// This many folders side by side are shown as the one folder around them.
const SIDE_BY_SIDE: usize = 3;

/// The folders (and registry keys) that hold a game's saves.
pub fn save_folders(game: &ApiGame) -> Vec<String> {
    let files = game.files.iter().filter(|(_, file)| !file.ignored);
    let keys = game.registry.iter().filter(|(_, key)| !key.ignored);

    let mut folders = BTreeSet::new();
    for (path, _) in files.filter(|(_, file)| file.change != Change::Removed) {
        match parent(path) {
            Some(folder) if !is_shared(folder) => folders.insert(folder.to_string()),
            // Showing all of Documents because of one file in it would be misleading.
            _ => folders.insert(path.clone()),
        };
    }
    for (path, _) in keys.filter(|(_, key)| key.change != Change::Removed) {
        folders.insert(path.clone());
    }

    let folders = merge_side_by_side(keep_outermost(folders));
    folders.iter().map(|path| path.replace('/', "\\")).collect()
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

/// Leaves out every folder that is inside another one in the list.
fn keep_outermost(folders: BTreeSet<String>) -> BTreeSet<String> {
    let is_inside_another = |folder: &str| {
        // Walks up through the parents, one at a time.
        let mut outer = parent(folder);
        while let Some(path) = outer {
            if folders.contains(path) {
                return true;
            }
            outer = parent(path);
        }
        false
    };
    let outermost = folders.iter().filter(|folder| !is_inside_another(folder));
    outermost.cloned().collect()
}

/// Shows `Saves\slot1`, `Saves\slot2` and `Saves\slot3` as just `Saves`.
fn merge_side_by_side(mut folders: BTreeSet<String>) -> BTreeSet<String> {
    loop {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for folder in folders.iter().filter_map(|folder| parent(folder)) {
            *counts.entry(folder).or_default() += 1;
        }
        let around = counts
            .into_iter()
            .find(|(folder, count)| *count >= SIDE_BY_SIDE && !is_shared(folder))
            .map(|(folder, _)| folder.to_string());
        let Some(around) = around else {
            return folders;
        };
        folders.insert(around);
        folders = keep_outermost(folders);
    }
}

/// True for folders that belong to Windows or to many programs, such as Documents.
pub fn is_shared(folder: &str) -> bool {
    let lower = folder.to_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    // Each line is the shape of a path. `_` stands for any one name, `..` for any number.
    match parts.as_slice() {
        [_] | [_, "users"] | [_, "users", _] | [_, "software"] => true,
        [_, "programdata" | "program files" | "program files (x86)"] => true,
        [_, "users", _, inside @ ..] => matches!(
            inside,
            ["documents" | "desktop" | "downloads" | "saved games" | "appdata" | "onedrive"]
                | ["appdata", "local" | "locallow" | "roaming"]
                | ["onedrive", "documents" | "desktop"]
                | [.., "documents", "my games"]
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ludusavi::ApiItem;

    fn folders(files: &[&str]) -> Vec<String> {
        let items = files.iter().map(|path| {
            let path = path.replace("~", "C:/Users/me");
            (path, ApiItem::default())
        });
        save_folders(&ApiGame {
            files: items.collect(),
            ..ApiGame::default()
        })
    }

    #[test]
    fn shows_the_outermost_folder() {
        let files = [
            "~/Documents/Game/save.dat",
            "~/Documents/Game/Config/a.ini",
            "~/Documents/Game 2/save.dat",
        ];
        let expected = [
            r"C:\Users\me\Documents\Game",
            r"C:\Users\me\Documents\Game 2",
        ];
        assert_eq!(folders(&files), expected);
    }

    #[test]
    fn merges_many_folders_next_to_each_other() {
        let slots = ["D:/G/Saves/1/a", "D:/G/Saves/2/a", "D:/G/Saves/3/a"];
        assert_eq!(folders(&slots), [r"D:\G\Saves"]);
        assert_eq!(folders(&slots[..2]), [r"D:\G\Saves\1", r"D:\G\Saves\2"]);
    }

    #[test]
    fn never_points_at_a_folder_many_programs_use() {
        let files = [
            "~/AppData/Local/A/1.sav",
            "~/AppData/Local/B/1.sav",
            "~/AppData/Local/C/1.sav",
            "~/OneDrive/Documents/game.ini",
        ];
        let expected = [
            r"C:\Users\me\AppData\Local\A",
            r"C:\Users\me\AppData\Local\B",
            r"C:\Users\me\AppData\Local\C",
            r"C:\Users\me\OneDrive\Documents\game.ini",
        ];
        assert_eq!(folders(&files), expected);
    }

    #[test]
    fn leaves_out_files_that_are_gone() {
        let removed = ApiItem {
            change: Change::Removed,
            ..ApiItem::default()
        };
        let game = ApiGame {
            files: BTreeMap::from([("D:/Old/save.dat".into(), removed)]),
            registry: BTreeMap::from([(
                "HKEY_CURRENT_USER/Software/Game".into(),
                ApiItem::default(),
            )]),
            ..ApiGame::default()
        };
        assert_eq!(save_folders(&game), [r"HKEY_CURRENT_USER\Software\Game"]);
    }
}

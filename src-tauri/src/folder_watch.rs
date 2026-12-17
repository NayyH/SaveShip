//! Notices when a game writes to an emulator folder, so it can be backed up a little later.
//! Windows reports the changes, so nothing has to look through the folders again and again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::ludusavi::Ludusavi;
use crate::unlisted_saves::app_id;

/// A game is backed up once its files haven't changed for this long.
pub const QUIET: Duration = Duration::from_secs(10);
/// Changes this soon after a restore are the restore's own.
const AFTER_RESTORE: Duration = Duration::from_secs(3);

/// App ID folders that changed, and when they last did.
type Changes = Arc<Mutex<BTreeMap<PathBuf, Instant>>>;

#[derive(Default)]
pub struct FolderWatch {
    /// Watching stops when this is dropped.
    watcher: Option<RecommendedWatcher>,
    watched: Vec<PathBuf>,
    scans_seen: Option<u64>,
    changes: Changes,
}

impl FolderWatch {
    /// Watches the emulator folders that exist. Which ones do is only checked at the start
    /// and after each scan, such as the one Rescan starts.
    pub fn refresh(&mut self, ludusavi: &Ludusavi) {
        let scans = ludusavi.scans();
        if self.scans_seen == Some(scans) {
            return;
        }
        self.scans_seen = Some(scans);
        let folders = ludusavi
            .emulator_folders()
            .into_iter()
            .map(|folder| folder.path);
        let folders: Vec<PathBuf> = folders.filter(|folder| folder.is_dir()).collect();
        if folders == self.watched && self.watcher.is_some() {
            return;
        }

        self.watcher = None;
        self.watched.clear();
        let changes = self.changes.clone();
        let parents = folders.clone();
        // `move` gives the closure its own copies. Windows calls it on a thread of its own.
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let Ok(event) = event else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                return; // Reading a file changes nothing.
            }
            let now = Instant::now();
            let mut changes = lock(&changes);
            for path in &event.paths {
                if let Some(folder) = app_id_folder(&parents, path) {
                    changes.insert(folder, now);
                }
            }
        });
        let Ok(mut watcher) = watcher else {
            return; // Then the backup after a game closes still works.
        };
        for folder in &folders {
            let _ = watcher.watch(folder, RecursiveMode::Recursive);
        }
        self.watcher = Some(watcher);
        self.watched = folders;
    }

    /// The App ID folders that changed and have been quiet since. Changes SaveShip made
    /// itself, in a restore, don't count.
    pub fn quiet_folders(&self, now: Instant, own_changes: Option<Instant>) -> Vec<PathBuf> {
        let mut changes = lock(&self.changes);
        if let Some(own) = own_changes {
            changes.retain(|_, time| *time > own + AFTER_RESTORE);
        }
        let is_quiet = |time: &Instant| now.saturating_duration_since(*time) >= QUIET;
        let quiet: Vec<PathBuf> = changes
            .iter()
            .filter(|(_, time)| is_quiet(time))
            .map(|(folder, _)| folder.clone())
            .collect();
        for folder in &quiet {
            changes.remove(folder);
        }
        quiet
    }

    /// Hands a folder back, to come out of `quiet_folders` again at `time`.
    pub fn later(&self, folder: PathBuf, time: Instant) {
        let changed = time.checked_sub(QUIET).unwrap_or(time);
        lock(&self.changes).entry(folder).or_insert(changed);
    }

    #[cfg(test)]
    fn changed(&self, folder: &Path, time: Instant) {
        lock(&self.changes).insert(folder.to_path_buf(), time);
    }
}

fn lock(changes: &Changes) -> MutexGuard<'_, BTreeMap<PathBuf, Instant>> {
    changes.lock().unwrap_or_else(|e| e.into_inner())
}

/// The folder named after an App ID that `path` is in, right inside a watched folder or
/// one level deeper.
fn app_id_folder(watched: &[PathBuf], path: &Path) -> Option<PathBuf> {
    let parent = watched.iter().find(|parent| path.starts_with(parent))?;
    let rest = path.strip_prefix(parent).ok()?;
    let mut folder = parent.clone();
    for part in rest.components().take(2) {
        folder.push(part);
        if app_id(&folder).is_some() {
            return Some(folder);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_id_folder() {
        let watched = [PathBuf::from(r"C:\Public\Steam"), PathBuf::from(r"C:\GSE")];
        let find = |path: &str| app_id_folder(&watched, Path::new(path));
        let rune = Some(PathBuf::from(r"C:\Public\Steam\RUNE\77"));
        assert_eq!(find(r"C:\Public\Steam\RUNE\77\remote\slot.sav"), rune);
        assert_eq!(find(r"C:\Public\Steam\RUNE\77"), rune);
        assert_eq!(
            find(r"C:\GSE\78\stats.ini"),
            Some(PathBuf::from(r"C:\GSE\78"))
        );
        assert_eq!(find(r"C:\GSE\settings\name.txt"), None);
        assert_eq!(find(r"C:\Other\77\slot.sav"), None);
    }

    #[test]
    fn waits_until_the_files_are_quiet() {
        let watch = FolderWatch::default();
        let folder = Path::new(r"C:\GSE\78");
        let start = Instant::now();
        watch.changed(folder, start);
        assert!(watch.quiet_folders(start + QUIET / 2, None).is_empty());
        watch.changed(folder, start + QUIET / 2);
        assert!(
            watch.quiet_folders(start + QUIET, None).is_empty(),
            "it changed again"
        );
        let quiet = watch.quiet_folders(start + QUIET * 2, None);
        assert_eq!(quiet, [folder]);
        assert!(
            watch.quiet_folders(start + QUIET * 3, None).is_empty(),
            "only once"
        );

        watch.later(folder.to_path_buf(), start + QUIET * 5);
        assert!(watch.quiet_folders(start + QUIET * 4, None).is_empty());
        assert_eq!(watch.quiet_folders(start + QUIET * 5, None), [folder]);
    }

    #[test]
    fn ignores_what_a_restore_wrote() {
        let watch = FolderWatch::default();
        let folder = Path::new(r"C:\GSE\78");
        let start = Instant::now();
        watch.changed(folder, start);
        let restored = Some(start);
        assert!(watch.quiet_folders(start + QUIET, restored).is_empty());
        watch.changed(folder, start + AFTER_RESTORE * 2);
        let later = start + AFTER_RESTORE * 2 + QUIET;
        assert_eq!(watch.quiet_folders(later, restored), [folder]);
    }
}

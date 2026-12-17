//! Backs up a game shortly after it closes, and everything once a day if that is on.
//! All of this runs on one background thread that looks around every few seconds.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::AppState;
use crate::folder_watch::FolderWatch;
use crate::library::GameFolders;
use crate::ludusavi::Ludusavi;
use crate::running_games::{GameMatcher, Programs};

const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Games often write their last files, and Steam syncs them, just after closing.
const WAIT_AFTER_CLOSING: Duration = Duration::from_secs(15);
const WAIT_BEFORE_RETRY: Duration = Duration::from_secs(60);
const TRIES: u32 = 3;
/// Backups because an emulator folder changed are at least this far apart for each game.
const TIME_BETWEEN_CHANGES: Duration = Duration::from_secs(10 * 60);

const ONE_DAY: u64 = 24 * 60 * 60;
const DAILY_FILE: &str = "last-daily-backup.json";
const WAIT_AFTER_FAILED_DAILY: Duration = Duration::from_secs(60 * 60);

/// Starts the background thread. `move` hands `app` over to it.
pub fn start(app: AppHandle) {
    thread::spawn(move || {
        let mut watcher = Watcher::default();
        let mut daily = Daily::default();
        loop {
            thread::sleep(LOOK_EVERY);
            let ludusavi = &app.state::<AppState>().ludusavi;
            let playing = watcher.look(&app, ludusavi);
            // Reading every save could make a game stutter, so wait until it's closed.
            if !playing {
                daily.run_if_due(&app, ludusavi);
            }
        }
    });
}

/// Backs up everything now. Used by the tray menu and the daily backup.
pub fn back_up_everything(app: &AppHandle) -> Result<(), String> {
    let ludusavi = &app.state::<AppState>().ludusavi;
    ludusavi.scan()?;
    let report = ludusavi.back_up(None)?;
    if !report.failed.is_empty() {
        let names = report.failed.join(", ");
        return Err(format!(
            "Couldn't fully back up {names}. Close the game and try again."
        ));
    }
    let text = match report.backed_up.len() {
        0 if report.unchanged.is_empty() => "There was nothing to back up.".to_string(),
        0 => "Every game was already backed up.".to_string(),
        1 => format!("Backed up {}.", report.backed_up[0]),
        count => format!("Backed up {count} games."),
    };
    announce(app, &text, false);
    Ok(())
}

// ---------- When a game closes ----------

#[derive(Default)]
struct Watcher {
    programs: Option<Programs>,
    folders: GameFolders,
    /// Which version of Ludusavi's game list `folders` came from.
    folders_from: Option<u64>,
    tracker: Tracker,
    /// Emulator folders, where a game can save without SaveShip seeing it run.
    emulator_folders: FolderWatch,
    /// When a change in those last led to a backup of each game.
    changes_backed_up: BTreeMap<String, Instant>,
}

impl Watcher {
    /// Returns true if a game from the library is running.
    fn look(&mut self, app: &AppHandle, ludusavi: &Ludusavi) -> bool {
        let Ok(settings) = ludusavi.settings() else {
            return false; // The window already shows this problem.
        };
        let list_modified = ludusavi.game_list_modified();
        if self.folders_from != Some(list_modified)
            && let Ok(folders) = ludusavi.game_folders()
        {
            self.folders = folders;
            self.folders_from = Some(list_modified);
        }

        let library = ludusavi.games_with_saves();
        let found = ludusavi.found_programs();
        let matcher = GameMatcher {
            folders: &self.folders,
            library: &library,
            programs: &settings.programs,
            found: &found,
        };
        if self.programs.is_none() {
            self.programs = Programs::new().ok();
        }
        let Some(programs) = &mut self.programs else {
            return false; // Windows can't list programs right now. Try again next time.
        };
        let games = matcher.games(&programs.running());
        let playing = games.iter().any(|name| library.contains(name));
        let now = Instant::now();
        self.plan_for_changed_folders(app, ludusavi, &games, now);

        let closed = self.tracker.update(games, now);
        for game in closed {
            if !settings.auto_backup || settings.backup_folder.is_none() {
                self.tracker.done(&game);
                continue;
            }
            match back_up_closed_game(ludusavi, &game) {
                Ok(backed_up) => {
                    self.tracker.done(&game);
                    if backed_up {
                        announce(app, &format!("Backed up {game}."), false);
                    }
                }
                Err(problem) => {
                    // The game may still be writing, so only complain after a few tries.
                    if self.tracker.failed(&game, Instant::now()) {
                        announce(app, &format!("Couldn't back up {game}. {problem}"), true);
                    }
                }
            }
        }
        playing
    }

    /// Plans a backup of each game whose emulator folder changed, once it has been quiet.
    fn plan_for_changed_folders(
        &mut self,
        app: &AppHandle,
        ludusavi: &Ludusavi,
        running: &BTreeSet<String>,
        now: Instant,
    ) {
        self.emulator_folders.refresh(ludusavi);
        let quiet = self
            .emulator_folders
            .quiet_folders(now, ludusavi.own_changes());
        if quiet.is_empty() {
            return;
        }
        // A folder SaveShip doesn't know yet is a game's first save.
        let is_new = |folder: &PathBuf| ludusavi.emulator_game_in(folder).is_none();
        if quiet.iter().any(is_new) && ludusavi.add_new_emulator_games().is_ok() {
            let _ = app.emit("library-changed", ());
        }
        for folder in quiet {
            let Some(game) = ludusavi.emulator_game_in(&folder) else {
                continue;
            };
            // While it runs, the backup after it closes takes care of this.
            if running.contains(&game) {
                continue;
            }
            // Each backup can push out the oldest one, so not too often.
            if let Some(last) = self.changes_backed_up.get(&game)
                && now.saturating_duration_since(*last) < TIME_BETWEEN_CHANGES
            {
                self.emulator_folders
                    .later(folder, *last + TIME_BETWEEN_CHANGES);
                continue;
            }
            self.tracker.back_up_soon(&game, now);
            self.changes_backed_up.insert(game, now);
        }
    }
}

/// Returns false if there was nothing new to back up.
fn back_up_closed_game(ludusavi: &Ludusavi, game: &str) -> Result<bool, String> {
    let report = ludusavi.back_up_after_playing(game)?;
    if report.failed.is_empty() {
        Ok(!report.backed_up.is_empty())
    } else {
        Err("Some of its files couldn't be read.".into())
    }
}

/// Remembers which games are running, and which have closed but aren't backed up yet.
#[derive(Default)]
struct Tracker {
    running: BTreeSet<String>,
    closed: BTreeMap<String, Closed>,
}

struct Closed {
    back_up_at: Instant,
    tries: u32,
}

impl Tracker {
    /// Takes the games running now, and returns the closed ones to back up now.
    fn update(&mut self, running: BTreeSet<String>, now: Instant) -> Vec<String> {
        for game in self.running.difference(&running) {
            let closed = Closed {
                back_up_at: now + WAIT_AFTER_CLOSING,
                tries: 0,
            };
            self.closed.insert(game.clone(), closed);
        }
        // If a game was opened again, wait until it closes again.
        self.closed.retain(|game, _| !running.contains(game));
        self.running = running;

        let ready = self.closed.iter().filter(|(_, c)| c.back_up_at <= now);
        ready.map(|(game, _)| game.clone()).collect()
    }

    /// Backs up a game at the next look, unless it is already planned.
    fn back_up_soon(&mut self, game: &str, now: Instant) {
        let closed = Closed {
            back_up_at: now,
            tries: 0,
        };
        self.closed.entry(game.to_string()).or_insert(closed);
    }

    fn done(&mut self, game: &str) {
        self.closed.remove(game);
    }

    /// Plans another try. Returns true if there have been enough.
    fn failed(&mut self, game: &str, now: Instant) -> bool {
        let Some(closed) = self.closed.get_mut(game) else {
            return true;
        };
        closed.tries += 1;
        closed.back_up_at = now + WAIT_BEFORE_RETRY;
        let give_up = closed.tries >= TRIES;
        if give_up {
            self.closed.remove(game);
        }
        give_up
    }
}

// ---------- Once a day ----------

#[derive(Default)]
struct Daily {
    /// Set after a failure, so it isn't tried again every few seconds.
    wait_until: Option<Instant>,
    complained: bool,
}

impl Daily {
    fn run_if_due(&mut self, app: &AppHandle, ludusavi: &Ludusavi) {
        let on = ludusavi
            .settings()
            .is_ok_and(|settings| settings.daily_backup && settings.backup_folder.is_some());
        let waiting = self.wait_until.is_some_and(|time| Instant::now() < time);
        if !on || waiting || !is_daily_due(ludusavi.load_data(DAILY_FILE), seconds_now()) {
            return;
        }
        match back_up_everything(app) {
            Ok(()) => {
                let _ = ludusavi.save_data(DAILY_FILE, &seconds_now());
                *self = Self::default();
            }
            Err(problem) => {
                self.wait_until = Some(Instant::now() + WAIT_AFTER_FAILED_DAILY);
                if !self.complained {
                    announce(app, &format!("The daily backup failed. {problem}"), true);
                    self.complained = true;
                }
            }
        }
    }
}

fn is_daily_due(last: Option<u64>, now: u64) -> bool {
    // If the last time is in the future, the clock was changed. Back up to be safe.
    last.is_none_or(|last| last > now || now - last >= ONE_DAY)
}

fn seconds_now() -> u64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    since_1970.map_or(0, |time| time.as_secs())
}

// ---------- Telling the user ----------

#[derive(Serialize, Clone)]
struct Announcement<'a> {
    text: &'a str,
    error: bool,
}

/// Tells the window to refresh, and shows a Windows notification if the window
/// isn't being looked at.
pub fn announce(app: &AppHandle, text: &str, error: bool) {
    let _ = app.emit("background-backup", Announcement { text, error });

    let looking = app
        .get_webview_window("main")
        .is_some_and(|window| window.is_focused().unwrap_or(false));
    let settings = app.state::<AppState>().ludusavi.settings();
    if !looking && (error || settings.is_ok_and(|settings| settings.notify)) {
        notify(app, text);
    }
}

pub fn notify(app: &AppHandle, text: &str) {
    let notification = app.notification().builder().title("SaveShip").body(text);
    // Notifications may be turned off in Windows, and nothing depends on them.
    let _ = notification.show();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn backs_up_once_a_little_after_closing() {
        let mut tracker = Tracker::default();
        let start = Instant::now();
        assert!(tracker.update(running(&["A", "B"]), start).is_empty());
        assert!(
            tracker.update(running(&["B"]), start).is_empty(),
            "too soon"
        );

        let later = start + WAIT_AFTER_CLOSING;
        assert_eq!(tracker.update(running(&["B"]), later), ["A"]);
        tracker.done("A");
        assert!(tracker.update(running(&["B"]), later).is_empty());
    }

    #[test]
    fn waits_again_if_the_game_is_reopened() {
        let mut tracker = Tracker::default();
        let start = Instant::now();
        tracker.update(running(&["A"]), start);
        tracker.update(running(&[]), start);
        let later = start + WAIT_AFTER_CLOSING;
        assert!(tracker.update(running(&["A"]), later).is_empty());
        assert!(tracker.update(running(&[]), later).is_empty());
        assert_eq!(
            tracker.update(running(&[]), later + WAIT_AFTER_CLOSING),
            ["A"]
        );
    }

    #[test]
    fn retries_a_failed_backup_before_giving_up() {
        let mut tracker = Tracker::default();
        let mut now = Instant::now();
        tracker.update(running(&["A"]), now);
        tracker.update(running(&[]), now);
        now += WAIT_AFTER_CLOSING;
        for attempt in 1..=TRIES {
            assert_eq!(tracker.update(running(&[]), now), ["A"]);
            assert_eq!(tracker.failed("A", now), attempt == TRIES);
            assert!(tracker.update(running(&[]), now).is_empty());
            now += WAIT_BEFORE_RETRY;
        }
        assert!(tracker.update(running(&[]), now).is_empty());
    }

    #[test]
    fn daily_backup_is_due_after_24_hours() {
        assert!(is_daily_due(None, 5));
        assert!(!is_daily_due(Some(1000), 1000 + ONE_DAY - 1));
        assert!(is_daily_due(Some(1000), 1000 + ONE_DAY));
        assert!(is_daily_due(Some(1000), 10), "the clock was set back");
    }
}

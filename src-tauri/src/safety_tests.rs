//! Runs the real Ludusavi on fake saves in a temp folder. The game list is turned off
//! or replaced by a fake one, and there are no roots, so real saves are never looked at.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::cloud_games::Platforms;
use crate::library::Game;
use crate::ludusavi::Ludusavi;
use crate::running_games::{GameMatcher, Programs};
use crate::settings::Settings;

const GAME: &str = "Test Quest";
/// In the fake game list, with Steam Cloud support.
const CLOUD_GAME: &str = "Cloud Quest";

struct FakePc {
    folder: PathBuf,
    saves: PathBuf,
    ludusavi: Ludusavi,
}

impl FakePc {
    fn new(test: &str) -> Self {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("saveship-test-{id}-{test}"));
        // Brackets and braces check that oddly named folders work too.
        let saves = folder.join("[Demo] {Saves} (1)");
        let config = folder.join("data").join("ludusavi");
        for path in [&saves, &config, &folder.join("backups")] {
            fs::create_dir_all(path).unwrap();
        }
        let yaml = r#"{"manifest": {"enable": false}, "roots": [], "customGames": []}"#;
        fs::write(config.join("config.yaml"), yaml).unwrap();

        let exe = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("binaries/ludusavi-x86_64-pc-windows-msvc.exe");
        let pc = Self {
            ludusavi: Ludusavi::new(exe, folder.join("data")),
            saves,
            folder,
        };
        pc.write("slot1.sav", "version 1");
        pc.ludusavi.scan().unwrap();
        pc.ludusavi
            .add_game(GAME, &pc.saves.to_string_lossy(), &[])
            .unwrap();
        pc.ludusavi
            .set_backup_folder(pc.folder.join("backups"))
            .unwrap();
        pc
    }

    /// Also has a game with Steam Cloud support, which has to come from a game list.
    fn with_cloud_game(test: &str) -> Self {
        let pc = Self::new(test);
        pc.write_cloud_save("cloud 1");
        let config = pc.folder.join("data").join("ludusavi");
        let saves = pc.folder.join("cloud saves");
        let saves = saves.to_string_lossy().replace('\\', "/");
        let list = format!(
            r#"{{"{CLOUD_GAME}": {{"files": {{"{saves}": {{}}}}, "cloud": {{"steam": true}}}}}}"#
        );
        fs::write(config.join("manifest.yaml"), list).unwrap();
        // The address leads nowhere, so the fake list is never replaced by the real one.
        let text = fs::read_to_string(config.join("config.yaml")).unwrap();
        let mut yaml: serde_json::Value = serde_json::from_str(&text).unwrap();
        yaml["manifest"] = serde_json::json!({"enable": true, "url": "http://127.0.0.1:9/"});
        fs::write(config.join("config.yaml"), yaml.to_string()).unwrap();
        pc.ludusavi.scan().unwrap();
        pc
    }

    fn write_cloud_save(&self, text: &str) {
        let saves = self.folder.join("cloud saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("cloud.sav"), text).unwrap();
    }

    fn read_cloud_save(&self) -> String {
        fs::read_to_string(self.folder.join("cloud saves/cloud.sav")).unwrap()
    }

    fn skip_cloud_games(&self, cloud_platforms: Platforms) {
        let settings = Settings {
            skip_cloud_games: true,
            cloud_platforms,
            ..Settings::default()
        };
        self.ludusavi.save_preferences(settings).unwrap();
    }

    /// The game as the window gets it.
    fn game(&self, name: &str) -> Game {
        let games = self.ludusavi.library().unwrap().games;
        games.into_iter().find(|game| game.name == name).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.saves.join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.saves.join(file)).unwrap()
    }

    /// Backup IDs, newest first.
    fn ids(&self) -> Vec<String> {
        let mut all = self.ludusavi.all_backups().unwrap();
        let list = all.remove(GAME).unwrap_or_default();
        list.into_iter().map(|backup| backup.id).collect()
    }

    /// Backs up and returns the new backup's ID.
    fn back_up(&self) -> String {
        let report = self.ludusavi.back_up(Some(GAME)).unwrap();
        assert_eq!(report.backed_up, [GAME], "{report:?}");
        self.ids().remove(0)
    }
}

// Rust runs `drop` automatically when a value goes away, so this always cleans up.
impl Drop for FakePc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn scanning_backs_up_nothing() {
    let pc = FakePc::new("scan");
    pc.ludusavi.scan().unwrap();

    let library = pc.ludusavi.library().unwrap();
    assert_eq!(library.games.len(), 1);
    let game = &library.games[0];
    assert_eq!(game.name, GAME);
    assert_eq!(game.save_bytes, 9);
    assert_eq!(game.save_folders, [pc.saves.to_string_lossy()]);
    assert_eq!(game.added_paths, [pc.saves.to_string_lossy()]);
    assert!(game.backups.is_empty());
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

#[test]
fn restore_can_be_undone() {
    let pc = FakePc::new("undo");
    let old = pc.back_up();
    pc.write("slot1.sav", "version 2, never backed up by hand");
    pc.write("slot2.sav", "a newer slot");

    let report = pc.ludusavi.restore(GAME, &old).unwrap();
    assert!(report.complete);
    assert_eq!(pc.read("slot1.sav"), "version 1");
    assert_eq!(pc.read("slot2.sav"), "a newer slot", "extra files are kept");

    let undo = report.undo_id.unwrap();
    let report = pc.ludusavi.restore(GAME, &undo).unwrap();
    assert!(report.complete);
    assert_eq!(pc.read("slot1.sav"), "version 2, never backed up by hand");
    assert_eq!(pc.read("slot2.sav"), "a newer slot");
}

#[test]
fn restoring_the_oldest_backup_does_not_delete_it() {
    let pc = FakePc::new("oldest");
    let oldest = pc.back_up();
    for version in 2..=10 {
        pc.write("slot1.sav", &format!("version {version}"));
        pc.back_up();
    }
    assert_eq!(pc.ids().len(), 10, "the limit is reached");
    pc.write("slot1.sav", "version 11");

    let report = pc.ludusavi.restore(GAME, &oldest).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 1");
    assert!(pc.ids().contains(&oldest));

    let undo = report.undo_id.unwrap();
    pc.ludusavi.restore(GAME, &undo).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 11");
}

#[test]
fn refuses_to_restore_while_the_game_holds_its_save_open() {
    let pc = FakePc::new("open");
    let old = pc.back_up();
    pc.write("slot1.sav", "version 2");

    // `share_mode(0)` is how a running game can block everyone else from a file.
    let running_game = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(pc.saves.join("slot1.sav"))
        .unwrap();
    let error = pc.ludusavi.restore(GAME, &old).unwrap_err();
    drop(running_game);

    assert!(error.contains("Nothing was restored"), "{error}");
    assert_eq!(pc.read("slot1.sav"), "version 2");
}

#[test]
fn refuses_to_restore_a_damaged_backup() {
    let pc = FakePc::new("damaged");
    pc.write("slot2.sav", "second slot");
    let old = pc.back_up();
    pc.write("slot1.sav", "version 2");

    let stored = find_file(&pc.folder.join("backups"), "slot2.sav").unwrap();
    fs::remove_file(stored).unwrap();

    let error = pc.ludusavi.restore(GAME, &old).unwrap_err();
    assert!(error.contains("missing or damaged"), "{error}");
    assert_eq!(pc.read("slot1.sav"), "version 2");
}

#[test]
fn refuses_to_replace_a_save_it_can_no_longer_back_up() {
    let pc = FakePc::new("uncovered");
    let old = pc.back_up();
    pc.write("slot1.sav", "version 2");
    pc.ludusavi
        .remove_added_path(GAME, &pc.saves.to_string_lossy())
        .unwrap();

    let error = pc.ludusavi.restore(GAME, &old).unwrap_err();
    assert!(error.contains("add its save folder again"), "{error}");
    assert_eq!(pc.read("slot1.sav"), "version 2");
}

#[test]
fn restores_saves_that_were_deleted() {
    let pc = FakePc::new("deleted");
    let old = pc.back_up();
    fs::remove_dir_all(&pc.saves).unwrap();

    let report = pc.ludusavi.restore(GAME, &old).unwrap();
    assert!(report.complete);
    assert_eq!(report.undo_id, None, "there was nothing to replace");
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

/// A new PC has the backup folder but not the list of games added by hand.
#[test]
fn restores_a_game_ludusavi_no_longer_knows() {
    let pc = FakePc::new("new-pc");
    let old = pc.back_up();
    pc.ludusavi
        .remove_added_path(GAME, &pc.saves.to_string_lossy())
        .unwrap();
    fs::remove_dir_all(&pc.saves).unwrap();

    assert!(pc.ludusavi.restore(GAME, &old).unwrap().complete);
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

/// The current save has files the safety backup would miss, because only part of
/// what the old backup contains is still included.
#[test]
fn refuses_when_the_safety_backup_is_only_partial() {
    let pc = FakePc::new("partial");
    let other = pc.folder.join("other saves");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("world.sav"), "world 1").unwrap();
    let other_path = other.to_string_lossy();
    pc.ludusavi.add_game(GAME, &other_path, &[]).unwrap();
    let old = pc.back_up();

    pc.ludusavi.remove_added_path(GAME, &other_path).unwrap();
    pc.write("slot1.sav", "version 2");
    fs::write(other.join("world.sav"), "world 2").unwrap();

    let error = pc.ludusavi.restore(GAME, &old).unwrap_err();
    assert!(error.contains("isn't in a backup"), "{error}");
    assert_eq!(pc.read("slot1.sav"), "version 2");
    let world = fs::read_to_string(other.join("world.sav")).unwrap();
    assert_eq!(world, "world 2");
}

#[test]
fn quick_backups_do_not_overwrite_each_other() {
    let pc = FakePc::new("quick");
    let first = pc.back_up();
    pc.write("slot1.sav", "version 2");
    let second = pc.back_up();
    assert_ne!(first, second);
}

#[test]
fn unchanged_saves_do_not_fill_up_the_backup_list() {
    let pc = FakePc::new("unchanged");
    pc.back_up();
    let report = pc.ludusavi.back_up(None).unwrap();
    assert_eq!(report.unchanged, [GAME]);
    assert_eq!(pc.ids().len(), 1);
}

#[test]
fn a_missing_backup_folder_is_an_error() {
    let pc = FakePc::new("unplugged");
    pc.back_up();
    fs::remove_dir_all(pc.folder.join("backups")).unwrap();

    assert!(pc.ludusavi.back_up(None).is_err());
    assert!(!pc.folder.join("backups").exists());
    assert!(pc.ludusavi.library().unwrap().backup_problem.is_some());
}

#[test]
fn rejects_folders_that_are_too_broad() {
    let pc = FakePc::new("broad");
    let too_broad = [pc.folder.join("Documents")];
    let add = |path: &Path| {
        let path = path.to_string_lossy();
        pc.ludusavi.add_game("X", &path, &too_broad)
    };
    assert!(add(Path::new("C:\\")).is_err());
    assert!(add(&pc.folder).is_err(), "contains Documents");
    assert!(add(&pc.folder.join("backups")).is_err());
    assert!(add(&pc.folder.join("nope")).is_err());
    assert!(pc.ludusavi.set_backup_folder(pc.saves.clone()).is_err());
    let own_files = pc.folder.join("data");
    assert!(pc.ludusavi.set_backup_folder(own_files).is_err());
}

/// Uses a real process, to check what Windows reports about it.
#[test]
fn notices_a_running_game_and_backs_it_up_after_it_closes() {
    let pc = FakePc::new("playing");
    let program = pc.folder.join("Games/TEST-Quest/quest.exe");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::copy(r"C:\Windows\System32\ping.exe", &program).unwrap();
    let mut game = std::process::Command::new(&program)
        .args(["-n", "60", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();

    let mut programs = Programs::new().unwrap();
    let mut playing = || {
        let matcher = GameMatcher {
            folders: &pc.ludusavi.game_folders().unwrap(),
            library: &pc.ludusavi.games_with_saves(),
            programs: &pc.ludusavi.settings().unwrap().programs,
        };
        matcher.games(&programs.running()).contains(GAME)
    };
    let while_open = playing();
    game.kill().unwrap();
    game.wait().unwrap();
    assert!(while_open);
    assert!(!playing());

    pc.write("slot1.sav", "version 2, longer");
    let report = pc.ludusavi.back_up_after_playing(GAME).unwrap();
    assert_eq!(report.backed_up, [GAME]);
    let library = pc.ludusavi.library().unwrap();
    assert_eq!(library.games[0].save_bytes, 17, "the size is updated too");
}

#[test]
fn keeps_as_many_backups_as_the_settings_say() {
    let pc = FakePc::new("keep");
    let fewer = Settings {
        keep_backups: 3,
        ..Settings::default()
    };
    pc.ludusavi.save_preferences(fewer).unwrap();
    for version in 1..=5 {
        pc.write("slot1.sav", &format!("version {version}"));
        pc.back_up();
    }
    assert_eq!(pc.ids().len(), 3);
}

#[test]
fn damaged_settings_are_never_overwritten() {
    let pc = FakePc::new("settings");
    let file = pc.folder.join("data/settings.json");
    fs::write(&file, "{ oops").unwrap();

    assert!(pc.ludusavi.back_up(None).is_err());
    assert!(pc.ludusavi.save_preferences(Settings::default()).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ oops");
}

fn find_file(folder: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            find_file(&path, name)
        } else {
            (entry.file_name() == name).then_some(path)
        }
    })
}

const STEAM: Platforms = Platforms {
    epic: false,
    gog: false,
    origin: false,
    steam: true,
    uplay: false,
};

#[test]
fn cloud_games_can_be_left_out() {
    let pc = FakePc::with_cloud_game("cloud");
    pc.skip_cloud_games(STEAM);

    let report = pc.ludusavi.back_up(None).unwrap();
    assert_eq!(report.backed_up, [GAME]);
    assert_eq!(report.skipped, [CLOUD_GAME]);
    let report = pc.ludusavi.back_up_after_playing(CLOUD_GAME).unwrap();
    assert!(report.backed_up.is_empty());
    assert_eq!(report.skipped, [CLOUD_GAME]);

    // It doesn't vanish from the library, not even after a new scan.
    pc.ludusavi.scan().unwrap();
    let game = pc.game(CLOUD_GAME);
    assert!(game.skipped);
    assert_eq!(game.save_bytes, 7);
    assert!(game.backups.is_empty());

    // It is still backed up when asked for by name, but that doesn't turn it back on.
    let report = pc.ludusavi.back_up(Some(CLOUD_GAME)).unwrap();
    assert_eq!(report.backed_up, [CLOUD_GAME]);
    pc.write_cloud_save("cloud 2");
    let report = pc.ludusavi.back_up(None).unwrap();
    assert_eq!(report.skipped, [CLOUD_GAME]);
    assert_eq!(pc.game(CLOUD_GAME).backups.len(), 1);
}

#[test]
fn restoring_a_left_out_cloud_game_is_just_as_safe() {
    let pc = FakePc::with_cloud_game("cloud-restore");
    pc.ludusavi.back_up(None).unwrap();
    pc.skip_cloud_games(STEAM);
    pc.write_cloud_save("cloud 2, never backed up");

    let game = pc.game(CLOUD_GAME);
    assert!(game.skipped);
    assert_eq!(game.backups.len(), 1, "old backups stay listed");

    let old = &game.backups[0].id;
    let report = pc.ludusavi.restore(CLOUD_GAME, old).unwrap();
    assert!(report.complete);
    assert_eq!(pc.read_cloud_save(), "cloud 1");

    let undo = report.undo_id.expect("the current save is backed up first");
    pc.ludusavi.restore(CLOUD_GAME, &undo).unwrap();
    assert_eq!(pc.read_cloud_save(), "cloud 2, never backed up");
}

#[test]
fn only_leaves_out_the_chosen_cloud_games() {
    let pc = FakePc::with_cloud_game("cloud-other");
    let everything_else = Platforms {
        epic: true,
        gog: true,
        origin: true,
        steam: false,
        uplay: true,
    };
    pc.skip_cloud_games(everything_else);
    assert!(!pc.game(CLOUD_GAME).skipped);
    pc.skip_cloud_games(STEAM);
    assert!(pc.game(CLOUD_GAME).skipped);
    assert!(!pc.game(GAME).skipped);

    // Steam knows nothing about a folder added by hand, so then it is backed up again.
    let extra = pc.folder.join("extra");
    fs::create_dir_all(&extra).unwrap();
    let extra = extra.to_string_lossy();
    pc.ludusavi.add_game(CLOUD_GAME, &extra, &[]).unwrap();
    assert!(!pc.game(CLOUD_GAME).skipped);
}

#[test]
fn backs_up_nothing_when_every_game_is_left_out() {
    let pc = FakePc::with_cloud_game("cloud-all");
    let path = pc.saves.to_string_lossy();
    pc.ludusavi.remove_added_path(GAME, &path).unwrap();
    pc.skip_cloud_games(STEAM);

    let report = pc.ludusavi.back_up(None).unwrap();
    assert_eq!(report.skipped, [CLOUD_GAME]);
    assert!(pc.ludusavi.all_backups().unwrap().is_empty());
}

#[test]
fn knows_which_saves_changed_since_their_backup() {
    let pc = FakePc::new("changed");
    pc.write("slot2.sav", "second slot");
    pc.back_up();
    pc.ludusavi.scan().unwrap();
    assert!(!pc.game(GAME).changed);

    pc.write("slot1.sav", "version 2, longer");
    fs::remove_file(pc.saves.join("slot2.sav")).unwrap();
    pc.ludusavi.scan().unwrap();
    let game = pc.game(GAME);
    assert!(game.changed);
    assert_eq!(game.save_bytes, 17, "the deleted file doesn't count");

    pc.back_up();
    assert!(!pc.game(GAME).changed);

    // With only a backup left, the game stays but has no saves on this PC.
    fs::remove_dir_all(&pc.saves).unwrap();
    pc.ludusavi.scan().unwrap();
    let game = pc.game(GAME);
    assert_eq!(game.save_bytes, 0);
    assert!(game.save_folders.is_empty());
    assert_eq!(game.backups.len(), 2);
}

#[test]
fn uses_a_default_backup_folder_only_the_first_time() {
    let pc = FakePc::new("default-folder");
    let documents = pc.folder.join("Documents");
    let default = documents.join("SaveShip");
    let use_default = || pc.ludusavi.use_default_backup_folder(&documents).unwrap();

    // A folder was already chosen.
    use_default();
    assert!(!default.exists());

    pc.ludusavi
        .edit_settings(|settings| settings.backup_folder = None)
        .unwrap();
    use_default();
    assert_eq!(pc.ludusavi.backup_folder().unwrap(), default);
    pc.back_up();

    // It went missing later, like on an unplugged drive.
    fs::remove_dir_all(&default).unwrap();
    use_default();
    assert!(!default.exists());
    assert!(pc.ludusavi.back_up(None).is_err());
    assert!(!default.exists());
}

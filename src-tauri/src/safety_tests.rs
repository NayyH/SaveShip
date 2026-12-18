//! Runs the real Ludusavi on fake saves in a temp folder. The game list is turned off
//! or replaced by a fake one, and there are no roots, so real saves are never looked at.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cloud_games::Platforms;
use crate::find_programs::{FoundProgram, FoundPrograms};
use crate::library::Game;
use crate::ludusavi::Ludusavi;
use crate::other_folders::{Effect, FoundBackup};
use crate::running_games::{GameMatcher, Programs};
use crate::settings::Settings;
use crate::unlisted_saves::{EmulatorFolder, OtherPlaces};

const GAME: &str = "Test Quest";
/// In the fake game list, with Steam Cloud support.
const CLOUD_GAME: &str = "Cloud Quest";
/// In the same list. It saves in the folder it is installed in.
const INSTALLED_GAME: &str = "Installed Quest";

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
        pc.add(GAME, &pc.saves).unwrap();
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
            r#"{{
                "{CLOUD_GAME}": {{
                    "files": {{"{saves}": {{}}}},
                    "cloud": {{"steam": true}},
                    "steam": {{"id": 77}}
                }},
                "Cloud Quest Collection": {{"steam": {{"id": 77}}}},
                "{INSTALLED_GAME}": {{"files": {{"<base>/saves": {{}}}}}}
            }}"#
        );
        fs::write(config.join("manifest.yaml"), list).unwrap();
        // The address leads nowhere, so the fake list is never replaced by the real one.
        let text = fs::read_to_string(config.join("config.yaml")).unwrap();
        let mut yaml: serde_json::Value = serde_json::from_str(&text).unwrap();
        yaml["manifest"] = serde_json::json!({"enable": true, "url": "http://127.0.0.1:9/"});
        fs::write(config.join("config.yaml"), yaml.to_string()).unwrap();
        pc.ludusavi.scan().unwrap();
        pc.install_cloud_game(STEAM);
        pc
    }

    /// As if SaveShip found the cloud game, installed with this platform.
    fn install_cloud_game(&self, launcher: Platforms) {
        let folder = self.folder.join("Cloud Quest install");
        let program = folder.join("quest.exe");
        fs::create_dir_all(&folder).unwrap();
        fs::write(&program, "").unwrap();
        let found = FoundProgram {
            folder,
            program,
            launcher,
        };
        let found = FoundPrograms::from([(CLOUD_GAME.to_string(), found)]);
        self.ludusavi
            .save_data("found-programs.json", &found)
            .unwrap();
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

    /// Adds a save folder to a game, and looks at its saves again, as the window does.
    fn add(&self, game: &str, folder: &Path) -> Result<(), String> {
        let folder = folder.to_string_lossy().into_owned();
        self.ludusavi.add_game(game, &[folder])?;
        self.ludusavi.rescan(game)
    }

    /// Takes away all save locations of the test game, so Ludusavi doesn't know it anymore.
    fn forget_game(&self) {
        self.ludusavi.set_save_locations(GAME, &[]).unwrap();
    }

    /// The save locations of a game, and whether there are saves in them.
    fn locations(&self, game: &str) -> Vec<(String, bool)> {
        let known = self.ludusavi.save_locations(game).unwrap();
        let locations = known.locations.into_iter();
        locations.map(|it| (it.text, it.found)).collect()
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
    let saves = pc.saves.to_string_lossy().into_owned();
    assert_eq!(pc.locations(GAME), [(saves, true)]);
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
    pc.forget_game();

    let error = pc.ludusavi.restore(GAME, &old).unwrap_err();
    assert!(error.contains("Check its save locations"), "{error}");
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
    pc.forget_game();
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
    pc.add(GAME, &other).unwrap();
    let old = pc.back_up();

    let only_one = [pc.saves.to_string_lossy().into_owned()];
    pc.ludusavi.set_save_locations(GAME, &only_one).unwrap();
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
    let add = |path: &Path| pc.add("X", path).unwrap_err();
    assert!(add(Path::new("C:\\")).contains("more than one"));
    assert!(add(&std::env::home_dir().unwrap()).contains("more than one"));
    assert!(add(&pc.folder).contains("overlaps your backup folder"));
    assert!(add(&pc.folder.join("backups")).contains("overlaps"));
    assert!(add(&pc.folder.join("nope")).contains("doesn't exist"));
    assert!(pc.add(" ", &pc.saves).is_err());
    assert!(pc.ludusavi.add_game("X", &[" ".into()]).is_err());
    // Only looking at what is really there shows that this leads to the backups.
    pc.back_up();
    let sneaky = format!("{}/back*", pc.folder.to_string_lossy());
    let error = pc.ludusavi.add_game("X", &[sneaky]).unwrap_err();
    assert!(error.contains("overlaps your backup folder"), "{error}");
    assert_eq!(pc.ludusavi.custom_games().unwrap().len(), 1);
    assert!(pc.ludusavi.set_backup_folder(pc.saves.clone()).is_err());
    let own_files = pc.folder.join("data");
    assert!(pc.ludusavi.set_backup_folder(own_files).is_err());
    let detour = pc.folder.join("backups").join("..").join("data");
    assert!(pc.ludusavi.set_backup_folder(detour).is_err());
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
            found: &pc.ludusavi.found_programs(),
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
    pc.add(CLOUD_GAME, &extra).unwrap();
    assert!(!pc.game(CLOUD_GAME).skipped);
}

#[test]
fn only_leaves_out_copies_from_a_platform_that_syncs_them() {
    let pc = FakePc::with_cloud_game("cloud-copy");
    pc.skip_cloud_games(STEAM);
    assert!(pc.game(CLOUD_GAME).skipped);

    // The user chose a program that is somewhere else.
    let other = pc.folder.join("other.exe");
    fs::write(&other, "").unwrap();
    pc.ludusavi.set_program(CLOUD_GAME, Some(other)).unwrap();
    assert!(!pc.game(CLOUD_GAME).skipped);
    pc.ludusavi.set_program(CLOUD_GAME, None).unwrap();
    assert!(pc.game(CLOUD_GAME).skipped);

    // Not from Steam, so nothing syncs this copy.
    pc.install_cloud_game(Platforms::default());
    assert!(!pc.game(CLOUD_GAME).skipped);
    let report = pc.ludusavi.back_up(None).unwrap();
    assert_eq!(report.backed_up, [CLOUD_GAME, GAME]);

    // Not installed, or not found.
    pc.install_cloud_game(STEAM);
    fs::remove_dir_all(pc.folder.join("Cloud Quest install")).unwrap();
    assert!(!pc.game(CLOUD_GAME).skipped);
}

#[test]
fn backs_up_nothing_when_every_game_is_left_out() {
    let pc = FakePc::with_cloud_game("cloud-all");
    pc.forget_game();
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

#[test]
fn backing_up_every_game_reports_progress() {
    let pc = FakePc::with_cloud_game("progress");
    let progress = RefCell::new(Vec::new());
    let back_up = || {
        progress.borrow_mut().clear();
        let add = |done| progress.borrow_mut().push(done);
        pc.ludusavi.back_up_with_progress(None, add).unwrap()
    };
    assert_eq!(back_up().backed_up, [CLOUD_GAME, GAME]);
    assert_eq!(*progress.borrow(), [0.0, 0.5, 1.0]);

    // Games without changes are left alone.
    pc.write("slot1.sav", "version 2");
    let report = back_up();
    assert_eq!(report.backed_up, [GAME]);
    assert_eq!(report.unchanged, [CLOUD_GAME]);
    assert_eq!(*progress.borrow(), [0.0, 1.0]);

    // An open save is still reported, and doesn't stop the other game.
    pc.write("slot1.sav", "version 3");
    pc.write_cloud_save("cloud 2");
    let running_game = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(pc.folder.join("cloud saves/cloud.sav"))
        .unwrap();
    let report = back_up();
    drop(running_game);
    assert_eq!(report.failed, [CLOUD_GAME]);
    assert_eq!(report.backed_up, [GAME]);
}

// ---------- Save locations ----------

#[test]
fn save_locations_can_be_added_changed_and_reset() {
    let pc = FakePc::with_cloud_game("locations");
    let cloud = pc.folder.join("cloud saves");
    let listed = cloud.to_string_lossy().into_owned();
    let extra = pc.folder.join("[extra] saves");
    fs::create_dir_all(&extra).unwrap();
    let extra_text = extra.to_string_lossy().into_owned();
    let set = |locations: &[&str]| {
        let locations: Vec<String> = locations.iter().map(|text| text.to_string()).collect();
        pc.ludusavi.set_save_locations(CLOUD_GAME, &locations)
    };
    let can_reset = || pc.ludusavi.save_locations(CLOUD_GAME).unwrap().can_reset;
    assert_eq!(pc.locations(CLOUD_GAME), [(listed.clone(), true)]);
    assert!(!can_reset());

    // Added to what Ludusavi knows. Blanks and repeats don't count.
    let key = r"HKEY_CURRENT_USER\Software\SaveShip Test Quest";
    set(&[&listed, &extra_text, "", &extra_text.to_uppercase(), key]).unwrap();
    let expected = [
        (listed.clone(), true),
        (extra_text.clone(), false),
        (key.to_string(), false),
    ];
    assert_eq!(pc.locations(CLOUD_GAME), expected);
    assert!(can_reset());
    fs::write(extra.join("extra.sav"), "12345").unwrap();
    pc.ludusavi.scan().unwrap();
    assert_eq!(pc.game(CLOUD_GAME).save_bytes, 7 + 5);
    pc.ludusavi.back_up(Some(CLOUD_GAME)).unwrap();
    assert!(find_file(&pc.folder.join("backups"), "extra.sav").is_some());

    // One of Ludusavi's own is left out, so only the other one is used from now on.
    set(&[&extra_text]).unwrap();
    // The window does this in the background after saving.
    pc.ludusavi.rescan(CLOUD_GAME).unwrap();
    assert_eq!(pc.locations(CLOUD_GAME), [(extra_text.clone(), true)]);
    assert_eq!(pc.game(CLOUD_GAME).save_bytes, 5);
    assert!(set(&[]).unwrap_err().contains("at least one"));

    // A location that was already there may be gone, but a new one has to exist.
    fs::remove_dir_all(&extra).unwrap();
    let pattern = format!("{}/cloud*/*.sav", pc.folder.to_string_lossy());
    let pattern = pattern.replace('\\', "/");
    set(&[&extra_text, &pattern]).unwrap_err();
    let kept = pc.locations(CLOUD_GAME).remove(0).0;
    set(&[&kept, &pattern]).unwrap();
    let expected = [(kept.clone(), false), (pattern, true)];
    assert_eq!(pc.locations(CLOUD_GAME), expected);
    assert!(set(&[&kept, r"C:\No Such\Saves"]).is_err());
    assert_eq!(pc.locations(CLOUD_GAME), expected, "nothing changed");

    pc.ludusavi.reset_save_locations(CLOUD_GAME).unwrap();
    pc.ludusavi.rescan(CLOUD_GAME).unwrap();
    assert_eq!(pc.locations(CLOUD_GAME), [(listed, true)]);
    assert_eq!(pc.game(CLOUD_GAME).save_bytes, 7);
    assert_eq!(pc.game(CLOUD_GAME).backups.len(), 1, "backups stay");
    assert_eq!(pc.read_cloud_save(), "cloud 1");
}

/// Changing save locations doesn't wait for a scan or a backup that is running.
#[test]
fn save_locations_change_while_a_scan_runs() {
    let pc = FakePc::new("locations-while-busy");
    let other = pc.folder.join("other saves");
    fs::create_dir_all(&other).unwrap();
    let both = [pc.saves.clone(), other].map(|path| path.to_string_lossy().into_owned());
    let (done, finished) = std::sync::mpsc::channel();
    // `scope` lets the other thread borrow `pc`, and waits for it at the end.
    std::thread::scope(|scope| {
        let _scan = pc.ludusavi.one_at_a_time();
        scope.spawn(|| {
            pc.ludusavi.save_locations(GAME).unwrap();
            pc.ludusavi.set_save_locations(GAME, &both).unwrap();
            done.send(()).unwrap();
        });
        let waited = finished.recv_timeout(std::time::Duration::from_secs(60));
        assert!(waited.is_ok(), "it waited for the scan");
    });
    pc.ludusavi.rescan(GAME).unwrap();
    assert_eq!(pc.locations(GAME).len(), 2);
}

/// The config is kept between reads, but a change to the file is always seen.
#[test]
fn config_changed_by_hand_is_seen() {
    let pc = FakePc::new("config-by-hand");
    let before = pc.ludusavi.read_config().unwrap();
    assert_eq!(before["customGames"].as_array().unwrap().len(), 1);
    let mut changed = before.clone();
    changed["customGames"] = serde_json::json!([]);
    let file = pc.folder.join("data").join("ludusavi").join("config.yaml");
    fs::write(file, changed.to_string()).unwrap();
    let after = pc.ludusavi.read_config().unwrap();
    assert!(after["customGames"].as_array().unwrap().is_empty());
    assert!(pc.locations(GAME).is_empty());
}

/// The old backup has files that the changed list no longer covers.
#[test]
fn removing_a_save_location_never_costs_a_save() {
    let pc = FakePc::with_cloud_game("location-removed");
    pc.ludusavi.back_up(Some(CLOUD_GAME)).unwrap();
    let old = pc.game(CLOUD_GAME).backups.remove(0).id;
    pc.write_cloud_save("cloud 2, never backed up");
    let other = pc.folder.join("other saves");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("other.sav"), "other").unwrap();
    let only_other = [other.to_string_lossy().into_owned()];
    pc.ludusavi
        .set_save_locations(CLOUD_GAME, &only_other)
        .unwrap();

    let error = pc.ludusavi.restore(CLOUD_GAME, &old).unwrap_err();
    assert!(error.contains("save locations first"), "{error}");
    assert_eq!(pc.read_cloud_save(), "cloud 2, never backed up");

    pc.ludusavi.reset_save_locations(CLOUD_GAME).unwrap();
    let undo = pc.ludusavi.restore(CLOUD_GAME, &old).unwrap().undo_id;
    assert_eq!(pc.read_cloud_save(), "cloud 1");
    pc.ludusavi.restore(CLOUD_GAME, &undo.unwrap()).unwrap();
    assert_eq!(pc.read_cloud_save(), "cloud 2, never backed up");
}

// ---------- Games that aren't from a store ----------

impl FakePc {
    /// Writes a file that may be in a new folder, and returns that folder.
    fn write_at(&self, file: &str, text: &str) -> PathBuf {
        let path = self.folder.join(file);
        let folder = path.parent().unwrap().to_path_buf();
        fs::create_dir_all(&folder).unwrap();
        fs::write(path, text).unwrap();
        folder
    }

    fn look_in_other_places(&mut self) {
        let emulator = |folder: &str, label: &str| EmulatorFolder {
            path: self.folder.join(folder),
            label: label.into(),
            groups: true,
        };
        self.ludusavi.places = OtherPlaces {
            // The second one doesn't exist, which is fine.
            emulators: vec![emulator("[emu]", "Emu"), emulator("No Such Emu", "Gone")],
            libraries: vec![self.folder.join("My Games"), self.folder.join("No Such")],
            ask_steam: false,
        };
    }

    fn names(&self) -> Vec<String> {
        let games = self.ludusavi.library().unwrap().games;
        games.into_iter().map(|game| game.name).collect()
    }
}

#[test]
fn finds_saves_of_a_steam_emulator() {
    let mut pc = FakePc::with_cloud_game("emulator");
    pc.look_in_other_places();
    pc.skip_cloud_games(STEAM);
    assert!(pc.game(CLOUD_GAME).skipped);
    let remote = pc.write_at("[emu]/RUNE/77/remote/slot.sav", "emulator 1");
    pc.write_at("[emu]/77/stats.ini", "123");
    pc.write_at("[emu]/settings/name.txt", "not a game");
    pc.write_at("[emu]/+77/slot.sav", "not an App ID");
    pc.ludusavi.scan().unwrap();

    assert_eq!(pc.names(), [CLOUD_GAME, GAME]);
    let game = pc.game(CLOUD_GAME);
    assert_eq!(game.save_bytes, 7 + 10 + 3);
    assert!(!game.skipped, "Steam doesn't have these saves in its cloud");
    assert_eq!(game.sources, ["Emu", "RUNE"]);
    assert!(!game.no_saves_confirmed && !game.can_rename);
    let found = pc.locations(CLOUD_GAME);
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|(_, found)| *found), "{found:?}");
    assert!(!pc.ludusavi.save_locations(CLOUD_GAME).unwrap().can_reset);

    // Backing up and restoring work as always.
    let back_up = || pc.ludusavi.back_up(Some(CLOUD_GAME)).unwrap().backed_up;
    let read = || fs::read_to_string(remote.join("slot.sav")).unwrap();
    assert_eq!(back_up(), [CLOUD_GAME]);
    let old = pc.game(CLOUD_GAME).backups.remove(0).id;
    fs::write(remote.join("slot.sav"), "emulator 2").unwrap();
    let undo = pc.ludusavi.restore(CLOUD_GAME, &old).unwrap().undo_id;
    assert_eq!(read(), "emulator 1");
    pc.ludusavi.restore(CLOUD_GAME, &undo.unwrap()).unwrap();
    assert_eq!(read(), "emulator 2");

    // The user can leave one out, and that stays so after a scan.
    let mut kept: Vec<String> = found.into_iter().map(|(text, _)| text).collect();
    kept.retain(|text| !text.ends_with(r"RUNE\77"));
    assert_eq!(kept.len(), 2);
    pc.ludusavi.set_save_locations(CLOUD_GAME, &kept).unwrap();
    pc.ludusavi.scan().unwrap();
    assert_eq!(pc.game(CLOUD_GAME).save_bytes, 7 + 3);
}

#[test]
fn names_games_the_game_list_doesnt_have() {
    let mut pc = FakePc::with_cloud_game("emulator-unknown");
    pc.look_in_other_places();
    let saves = pc.write_at("[emu]/CODEX/78/remote/slot.sav", "unknown 1");
    pc.write_at("[emu]/79/achievements.json", "{}");
    pc.write_at("[emu]/79/stats/1.bin", "1");
    pc.ludusavi.scan().unwrap();

    let unknown = "Unknown game (78)";
    assert_eq!(pc.names(), [CLOUD_GAME, GAME, unknown, "Unknown game (79)"]);
    let game = pc.game(unknown);
    assert_eq!((game.steam_id, game.save_bytes), (Some(78), 9));
    assert_eq!(game.sources, ["CODEX"]);
    assert!(game.can_rename && !game.no_saves_confirmed);
    assert!(
        pc.game("Unknown game (79)").no_saves_confirmed,
        "only achievements"
    );

    // A name that is taken, or a game from the game list, can't be used.
    for (old, new) in [
        (unknown, CLOUD_GAME),
        (unknown, GAME),
        (unknown, " "),
        (GAME, "X"),
    ] {
        assert!(pc.ludusavi.rename_game(old, new).is_err(), "{old} to {new}");
    }
    pc.ludusavi.set_excluded(unknown, true).unwrap();
    pc.ludusavi.rename_game(unknown, "Indie Quest").unwrap();
    assert_eq!(
        pc.names(),
        [CLOUD_GAME, "Indie Quest", GAME, "Unknown game (79)"]
    );
    let game = pc.game("Indie Quest");
    assert!(game.excluded && game.can_rename && game.save_bytes == 9);
    pc.ludusavi.scan().unwrap();
    assert!(
        pc.names().contains(&"Indie Quest".to_string()),
        "the name stays"
    );

    // After a backup the name can't change, because the backups are filed under it.
    pc.ludusavi.back_up(Some("Indie Quest")).unwrap();
    assert!(!pc.game("Indie Quest").can_rename);
    assert!(pc.ludusavi.rename_game("Indie Quest", "Other").is_err());
    fs::write(saves.join("slot.sav"), "unknown 2").unwrap();
    let id = pc.game("Indie Quest").backups[0].id.clone();
    pc.ludusavi.restore("Indie Quest", &id).unwrap();
    assert_eq!(
        fs::read_to_string(saves.join("slot.sav")).unwrap(),
        "unknown 1"
    );
}

#[test]
fn never_follows_a_junction_out_of_an_emulator_folder() {
    let mut pc = FakePc::with_cloud_game("emulator-junction");
    pc.look_in_other_places();
    let saves = pc.write_at("[emu]/RUNE/77/remote/slot.sav", "emulator 1");
    let outside = pc.write_at("outside/secret.txt", "not this game's");
    let link = saves.with_file_name("link");
    let mklink = format!(
        r#"/c mklink /J "{}" "{}""#,
        link.display(),
        outside.display()
    );
    let made = std::process::Command::new("cmd")
        .raw_arg(mklink)
        .output()
        .unwrap();
    assert!(made.status.success() && link.exists(), "{made:?}");
    pc.ludusavi.scan().unwrap();
    assert_eq!(
        pc.game(CLOUD_GAME).save_bytes,
        7 + 10,
        "the save, not the secret"
    );

    pc.ludusavi.back_up(Some(CLOUD_GAME)).unwrap();
    let backups = pc.folder.join("backups");
    assert!(find_file(&backups, "slot.sav").is_some());
    assert!(find_file(&backups, "secret.txt").is_none());
    assert_eq!(
        fs::read_to_string(outside.join("secret.txt")).unwrap(),
        "not this game's"
    );
}

#[test]
fn looks_in_emulator_folders_the_user_adds() {
    let pc = FakePc::with_cloud_game("emulator-own");
    let own = pc.write_at("My Emu/FitQuest/80/save.sav", "own 1");
    let own = own.parent().unwrap().parent().unwrap().to_path_buf();
    pc.ludusavi.set_emulator_folders(vec![own.clone()]).unwrap();
    pc.ludusavi.scan().unwrap();
    let game = pc.game("Unknown game (80)");
    assert_eq!(
        (game.save_bytes, game.sources),
        (5, vec!["FitQuest".to_string()])
    );

    // Not the backup folder, nor one that doesn't exist.
    for folder in [pc.folder.join("backups"), pc.folder.join("No Such")] {
        assert!(pc.ludusavi.set_emulator_folders(vec![folder]).is_err());
    }
    // The settings screen doesn't forget them.
    pc.ludusavi.save_preferences(Settings::default()).unwrap();
    assert_eq!(pc.ludusavi.settings().unwrap().emulator_folders, [own]);
}

#[test]
fn finds_the_first_save_a_game_makes_in_an_emulator() {
    let mut pc = FakePc::with_cloud_game("emulator-first");
    fs::remove_dir_all(pc.folder.join("cloud saves")).unwrap();
    pc.look_in_other_places();
    pc.ludusavi.scan().unwrap();
    assert!(!pc.ludusavi.games_with_saves().contains(CLOUD_GAME));

    pc.write_at("[emu]/RUNE/77/remote/slot.sav", "emulator 1");
    let report = pc.ludusavi.back_up_after_playing(CLOUD_GAME).unwrap();
    assert_eq!(report.backed_up, [CLOUD_GAME]);
    assert!(find_file(&pc.folder.join("backups"), "slot.sav").is_some());
}

#[test]
fn finds_saves_in_the_folder_of_a_game() {
    let mut pc = FakePc::with_cloud_game("installed");
    pc.look_in_other_places();
    pc.write_at("My Games/Installed Quest/saves/1.sav", "12345");
    pc.ludusavi.scan().unwrap();
    assert_eq!(pc.game(INSTALLED_GAME).save_bytes, 5);
    assert!(!pc.ludusavi.add_unlisted_saves().unwrap(), "nothing new");

    // Folders of backups have the same names, but aren't games.
    let library = pc.folder.join("My Games");
    pc.ludusavi.set_backup_folder(library).unwrap();
    assert!(pc.ludusavi.add_unlisted_saves().unwrap());
    pc.ludusavi.scan().unwrap();
    assert!(!pc.ludusavi.games_with_saves().contains(INSTALLED_GAME));
}

/// The very first scan has to read the game list before it can look for these.
#[test]
fn the_first_scan_already_finds_them() {
    let mut pc = FakePc::new("emulator-new");
    pc.look_in_other_places();
    pc.write_at("[emu]/RUNE/77/slot.sav", "emulator 1");
    assert_eq!(pc.ludusavi.game_list_modified(), 0);
    pc.ludusavi.scan().unwrap();
    let list = pc.folder.join("data/saveship-found-saves/list.json");
    let list = fs::read_to_string(list).unwrap();
    assert!(
        list.contains("Unknown game (77)"),
        "no game list has this ID: {list}"
    );
    assert_eq!(pc.game("Unknown game (77)").save_bytes, 10);
    assert_eq!(pc.game(GAME).save_bytes, 9);
}

// ---------- Removing a game added by hand ----------

/// This really uses the Recycle Bin, so each run leaves one tiny folder in there.
#[test]
fn a_game_added_by_hand_can_be_removed() {
    let pc = FakePc::with_cloud_game("remove-game");
    pc.back_up();
    pc.ludusavi.set_excluded(GAME, true).unwrap();
    assert!(pc.game(GAME).added_by_hand);
    assert!(!pc.game(CLOUD_GAME).added_by_hand);

    // A game from the game list stays, even with a location added by hand.
    let extra = pc.write_at("extra/cloud.sav", "extra");
    pc.add(CLOUD_GAME, &extra).unwrap();
    assert!(!pc.game(CLOUD_GAME).added_by_hand);
    for name in [CLOUD_GAME, "No Such Game"] {
        assert!(pc.ludusavi.remove_game(name).is_err(), "{name}");
    }
    assert_eq!(pc.locations(CLOUD_GAME).len(), 2);

    // Without the backup folder, its backups would bring it back, so nothing happens.
    let backups = pc.folder.join("backups");
    let away = pc.folder.join("backups away");
    fs::rename(&backups, &away).unwrap();
    assert!(pc.ludusavi.remove_game(GAME).is_err());
    fs::rename(&away, &backups).unwrap();
    assert!(pc.game(GAME).added_by_hand);

    pc.ludusavi.remove_game(GAME).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 1", "the save stays");
    assert!(
        !backups.join(GAME).exists(),
        "the backups are in the Recycle Bin"
    );
    let games = pc.ludusavi.library().unwrap().games;
    assert!(games.iter().all(|game| game.name != GAME));
    assert!(pc.ludusavi.settings().unwrap().excluded_games.is_empty());

    // A scan doesn't bring it back, and it can be added again.
    pc.ludusavi.scan().unwrap();
    assert!(!pc.ludusavi.games_with_saves().contains(GAME));
    pc.add(GAME, &pc.saves).unwrap();
    let game = pc.game(GAME);
    assert!(game.added_by_hand && !game.excluded);
    assert_eq!(game.save_bytes, 9);
}

// ---------- Games the user doesn't back up ----------

#[test]
fn an_excluded_game_is_only_backed_up_by_name() {
    let pc = FakePc::new("excluded");
    let old = pc.back_up();
    pc.write("slot1.sav", "version 2");
    pc.ludusavi.set_excluded(GAME, true).unwrap();
    // Saving the settings screen must not forget it.
    pc.ludusavi.save_preferences(Settings::default()).unwrap();

    pc.ludusavi.scan().unwrap();
    let game = pc.game(GAME);
    assert!(game.excluded && game.changed);
    assert_eq!(game.backups.len(), 1, "its backups stay");
    for report in [
        pc.ludusavi.back_up(None).unwrap(),
        pc.ludusavi.back_up_after_playing(GAME).unwrap(),
    ] {
        assert_eq!(report.skipped, [GAME]);
        assert!(report.backed_up.is_empty());
    }
    assert_eq!(pc.ids().len(), 1);

    // A restore still backs up the current save first.
    let undo = pc.ludusavi.restore(GAME, &old).unwrap().undo_id.unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 1");
    pc.ludusavi.restore(GAME, &undo).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 2");
    pc.write("slot1.sav", "version 3");
    pc.back_up();

    pc.ludusavi.set_excluded(GAME, false).unwrap();
    pc.write("slot1.sav", "version 4");
    assert_eq!(pc.ludusavi.back_up(None).unwrap().backed_up, [GAME]);
}

/// This really uses the Recycle Bin, so each run leaves one tiny folder in there.
#[test]
fn removing_backups_only_affects_that_game() {
    let pc = FakePc::with_cloud_game("remove");
    pc.ludusavi.back_up(None).unwrap();
    pc.write("slot1.sav", "version 2");
    pc.back_up();

    pc.ludusavi.remove_backups(GAME).unwrap();
    assert!(pc.ids().is_empty());
    assert!(!pc.folder.join("backups").join(GAME).exists());
    assert_eq!(pc.read("slot1.sav"), "version 2", "the save stays");
    assert_eq!(pc.game(CLOUD_GAME).backups.len(), 1, "other games too");

    // There is nothing left to remove, and a game without a name can't remove everything.
    for name in [GAME, "", ".", ".."] {
        assert!(pc.ludusavi.remove_backups(name).is_err(), "{name}");
    }
    assert_eq!(pc.game(CLOUD_GAME).backups.len(), 1);
    pc.back_up();
}

// ---------- Exporting ----------

#[test]
fn an_exported_zip_can_be_restored_from() {
    let pc = FakePc::new("export");
    let exported = pc.back_up();
    pc.write("slot1.sav", "version 2");
    pc.back_up();
    fs::write(pc.folder.join("backups/my notes.txt"), "not a backup").unwrap();

    let zip = pc.folder.join("export.zip");
    let progress = RefCell::new(Vec::new());
    let add = |done| progress.borrow_mut().push(done);
    assert_eq!(pc.ludusavi.export_backups(&zip, add).unwrap(), 1);
    assert_eq!(progress.borrow().first(), Some(&0.0));
    assert_eq!(progress.borrow().last(), Some(&1.0));
    assert!(!pc.folder.join("export.zip.part").exists());

    // Unpack it somewhere else, the way Windows would.
    let unpacked = pc.folder.join("unpacked");
    let mut archive = zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
    archive.extract(&unpacked).unwrap();
    assert!(!unpacked.join("my notes.txt").exists());

    pc.write("slot1.sav", "version 3");
    let report = pc
        .ludusavi
        .restore_from(&unpacked, GAME, &exported)
        .unwrap();
    assert!(report.complete);
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

#[test]
fn a_failed_export_leaves_everything_alone() {
    let pc = FakePc::new("export-fails");
    let zip = pc.folder.join("export.zip");
    let export = |zip: &Path| pc.ludusavi.export_backups(zip, |_| {}).unwrap_err();
    assert!(export(&zip).contains("no backups"));

    pc.back_up();
    let inside = pc.folder.join("backups").join("export.zip");
    assert!(export(&inside).contains("outside"));
    assert!(!inside.exists());

    // One backup file can't be read, and there is an earlier export with the same name.
    fs::write(&zip, "an earlier export").unwrap();
    let stored = find_file(&pc.folder.join("backups"), "slot1.sav").unwrap();
    let blocked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(stored)
        .unwrap();
    assert!(export(&zip).contains("didn't finish"));
    drop(blocked);
    assert_eq!(fs::read_to_string(&zip).unwrap(), "an earlier export");
    assert!(!pc.folder.join("export.zip.part").exists());
}

// ---------- Restoring from another folder ----------

/// Every file in a folder, with its content and when it was last changed.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            let modified = entry.metadata().unwrap().modified().unwrap();
            files.insert(path.clone(), (fs::read(&path).unwrap(), modified));
        }
    }
    files
}

impl FakePc {
    /// Backs everything up into a different folder, as if by an older PC. Afterwards
    /// SaveShip uses its own, still empty, backup folder again.
    fn old_pc_backups(&self) -> PathBuf {
        let old = self.folder.join("[old] {pc} (1)");
        fs::create_dir_all(&old).unwrap();
        self.ludusavi.set_backup_folder(old.clone()).unwrap();
        self.ludusavi.back_up(None).unwrap();
        self.use_own_backup_folder();
        old
    }

    fn use_own_backup_folder(&self) {
        let own = self.folder.join("backups");
        self.ludusavi.set_backup_folder(own).unwrap();
    }

    /// The newest backup of every game in a folder.
    fn look(&self, folder: &Path) -> Vec<FoundBackup> {
        self.ludusavi.look_in_folder(folder, None).unwrap().backups
    }
}

#[test]
fn restoring_from_another_folder_can_be_undone() {
    let pc = FakePc::new("other-folder");
    let old_pc = pc.old_pc_backups();
    pc.write("slot1.sav", "version 2, never backed up");
    let before = snapshot(&old_pc);

    let found = pc.look(&old_pc);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].game, GAME);
    assert_eq!(found[0].bytes, 9);
    assert_eq!(found[0].folders, [pc.saves.to_string_lossy()]);
    assert_eq!(found[0].effect, Effect::Replaces);
    assert_eq!(found[0].problem, None);
    assert_eq!(pc.read("slot1.sav"), "version 2, never backed up");
    assert!(pc.ids().is_empty(), "looking backs up nothing");

    let report = pc.ludusavi.restore_from(&old_pc, GAME, &found[0].id);
    let report = report.unwrap();
    assert!(report.complete);
    assert_eq!(pc.read("slot1.sav"), "version 1");
    assert!(snapshot(&old_pc) == before, "the other folder is untouched");
    assert_eq!(pc.look(&old_pc)[0].effect, Effect::Nothing);

    // The safety backup is in SaveShip's own folder, so the normal undo works.
    let undo = report.undo_id.unwrap();
    assert!(pc.ids().contains(&undo));
    pc.ludusavi.restore(GAME, &undo).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 2, never backed up");
}

#[test]
fn lists_every_version_of_one_game_but_only_the_newest_of_all_games() {
    let pc = FakePc::with_cloud_game("versions");
    let old_pc = pc.old_pc_backups();
    pc.ludusavi.set_backup_folder(old_pc.clone()).unwrap();
    pc.write("slot1.sav", "version 2, longer");
    let newest = pc.back_up();
    pc.use_own_backup_folder();

    let all = pc.look(&old_pc);
    let games: Vec<&str> = all.iter().map(|found| found.game.as_str()).collect();
    assert_eq!(games, [CLOUD_GAME, GAME]);
    assert_eq!(all[1].id, newest);
    assert_eq!(all[1].bytes, 17);

    let one = pc.ludusavi.look_in_folder(&old_pc, Some(GAME)).unwrap();
    let sizes: Vec<u64> = one.backups.iter().map(|found| found.bytes).collect();
    assert_eq!(sizes, [17, 9], "newest first");
    let oldest = &one.backups[1];
    assert_eq!(oldest.effect, Effect::Replaces);
    pc.ludusavi.restore_from(&old_pc, GAME, &oldest.id).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

#[test]
fn also_accepts_the_folder_of_a_single_game() {
    let pc = FakePc::with_cloud_game("one-game-folder");
    let old_pc = pc.old_pc_backups();

    let found = pc.ludusavi.look_in_folder(&old_pc.join(GAME), None);
    let found = found.unwrap();
    assert_eq!(found.folder, old_pc);
    assert_eq!(found.backups.len(), 1);
    assert_eq!(found.backups[0].game, GAME);

    let look = |game| pc.ludusavi.look_in_folder(&old_pc.join(CLOUD_GAME), game);
    assert!(look(Some(CLOUD_GAME)).is_ok());
    let error = look(Some(GAME)).unwrap_err();
    assert!(error.contains("No backups of Test Quest"), "{error}");
}

#[test]
fn explains_when_a_folder_has_no_backups() {
    let pc = FakePc::new("unrelated");
    let unrelated = pc.folder.join("holiday pictures");
    fs::create_dir_all(unrelated.join("beach")).unwrap();
    let look = || pc.ludusavi.look_in_folder(&unrelated, None).unwrap_err();
    assert!(look().contains("No backups were found"), "empty folders");

    fs::write(unrelated.join("beach/sea.jpg"), "waves").unwrap();
    // Only looks like one of Ludusavi's files.
    fs::write(unrelated.join("mapping.yaml"), "name: [").unwrap();
    let before = snapshot(&unrelated);
    assert!(look().contains("No backups were found"), "other files");
    assert!(snapshot(&unrelated) == before);

    fs::remove_dir_all(&unrelated).unwrap();
    assert!(look().contains("can't be found"), "missing folder");
}

/// One game's save is held open, so it can't be backed up. The others still go ahead.
#[test]
fn one_game_that_fails_does_not_stop_the_others() {
    let pc = FakePc::with_cloud_game("several");
    let old_pc = pc.old_pc_backups();
    pc.write("slot1.sav", "version 2");
    pc.write_cloud_save("cloud 2");
    let found = pc.look(&old_pc);
    assert_eq!(found.len(), 2);

    let running_game = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(pc.folder.join("cloud saves/cloud.sav"))
        .unwrap();
    let results: Vec<_> = found
        .iter()
        .map(|backup| pc.ludusavi.restore_from(&old_pc, &backup.game, &backup.id))
        .collect();
    drop(running_game);

    let error = results[0].as_ref().unwrap_err();
    assert!(error.contains("Nothing was restored"), "{error}");
    assert_eq!(pc.read_cloud_save(), "cloud 2");
    let report = results[1].as_ref().unwrap();
    assert!(report.complete && report.undo_id.is_some());
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

/// Ludusavi doesn't know the game on this PC, so there can't be a safety backup.
#[test]
fn refuses_to_replace_an_unknown_games_save_from_another_folder() {
    let pc = FakePc::new("other-unknown");
    let old_pc = pc.old_pc_backups();
    pc.write("slot1.sav", "version 2");
    pc.forget_game();

    let id = &pc.look(&old_pc)[0].id;
    let error = pc.ludusavi.restore_from(&old_pc, GAME, id).unwrap_err();
    assert!(error.contains("couldn't be backed up first"), "{error}");
    assert_eq!(pc.read("slot1.sav"), "version 2");

    // With nothing to replace, it is safe.
    fs::remove_dir_all(&pc.saves).unwrap();
    assert_eq!(pc.look(&old_pc)[0].effect, Effect::Adds);
    let report = pc.ludusavi.restore_from(&old_pc, GAME, id).unwrap();
    assert!(report.complete);
    assert_eq!(report.undo_id, None);
    assert_eq!(pc.read("slot1.sav"), "version 1");
}

#[test]
fn refuses_to_restore_from_another_folder_without_a_backup_folder() {
    let pc = FakePc::new("other-no-own");
    let old_pc = pc.old_pc_backups();
    let id = pc.look(&old_pc).remove(0).id;
    pc.write("slot1.sav", "version 2");
    fs::remove_dir_all(pc.folder.join("backups")).unwrap();

    assert!(pc.ludusavi.look_in_folder(&old_pc, None).is_err());
    assert!(pc.ludusavi.restore_from(&old_pc, GAME, &id).is_err());
    assert_eq!(pc.read("slot1.sav"), "version 2");
    assert!(!pc.folder.join("backups").exists());
}

#[test]
fn refuses_a_damaged_backup_in_another_folder() {
    let pc = FakePc::new("other-damaged");
    let old_pc = pc.old_pc_backups();
    pc.write("slot1.sav", "version 2");
    fs::remove_file(find_file(&old_pc, "slot1.sav").unwrap()).unwrap();

    let found = pc.look(&old_pc).remove(0);
    assert!(found.problem.unwrap().contains("missing or damaged"));
    assert!(pc.ludusavi.restore_from(&old_pc, GAME, &found.id).is_err());
    assert_eq!(pc.read("slot1.sav"), "version 2");
}

/// Left alone, Ludusavi would put these saves in someone else's user folder.
#[test]
fn refuses_saves_of_another_windows_user() {
    let pc = FakePc::new("other-user");
    let old_pc = pc.old_pc_backups();
    let mapping = find_file(&old_pc, "mapping.yaml").unwrap();
    let here = pc.saves.to_string_lossy().replace('\\', "/");
    let theirs = "C:/Users/saveship-nobody/Saves";
    let text = fs::read_to_string(&mapping).unwrap();
    assert!(text.contains(&here));
    fs::write(&mapping, text.replace(&here, theirs)).unwrap();

    let found = pc.look(&old_pc).remove(0);
    assert_eq!(found.folders, [theirs.replace('/', "\\")], "shows where");
    let error = pc.ludusavi.restore_from(&old_pc, GAME, &found.id);
    assert_eq!(error.unwrap_err(), found.problem.unwrap());
    assert!(!Path::new("C:/Users/saveship-nobody").exists());
}

/// Picking SaveShip's own folder has to protect the chosen backup from the limit too.
#[test]
fn picking_its_own_backup_folder_is_just_as_safe() {
    let pc = FakePc::new("own-folder");
    let oldest = pc.back_up();
    for version in 2..=10 {
        pc.write("slot1.sav", &format!("version {version}"));
        pc.back_up();
    }
    pc.write("slot1.sav", "version 11");

    let own = pc.folder.join("BACKUPS"); // Windows ignores upper and lower case.
    let report = pc.ludusavi.restore_from(&own, GAME, &oldest).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 1");
    assert!(pc.ids().contains(&oldest));
    let mapping = find_file(&own, "mapping.yaml").unwrap();
    let mapping = fs::read_to_string(mapping).unwrap();
    assert!(!mapping.contains("locked: true"), "unlocked again");

    pc.ludusavi.restore(GAME, &report.undo_id.unwrap()).unwrap();
    assert_eq!(pc.read("slot1.sav"), "version 11");
}

/// With its default settings, Ludusavi itself makes backups named "." and can make zips.
#[test]
fn restores_backups_made_by_ludusavi_itself() {
    let pc = FakePc::new("ludusavi-made");
    for format in ["simple", "zip"] {
        let folder = pc.folder.join(format);
        pc.write("slot1.sav", "version 1");
        pc.ludusavi
            .run_api(&[
                "backup",
                "--force",
                "--api",
                "--format",
                format,
                "--full-limit",
                "1",
                "--path",
                &folder.to_string_lossy(),
            ])
            .unwrap();
        pc.write("slot1.sav", "version 2");
        let before = snapshot(&folder);

        let found = pc.look(&folder).remove(0);
        assert_eq!(found.problem, None, "{format}");
        let report = pc.ludusavi.restore_from(&folder, GAME, &found.id);
        assert!(report.unwrap().undo_id.is_some());
        assert_eq!(pc.read("slot1.sav"), "version 1", "{format}");
        assert!(snapshot(&folder) == before, "{format}");
    }
}

#[test]
fn the_cloud_setting_does_not_affect_restoring_from_a_folder() {
    let pc = FakePc::with_cloud_game("other-cloud");
    let old_pc = pc.old_pc_backups();
    pc.skip_cloud_games(STEAM);
    pc.write_cloud_save("cloud 2, never backed up");

    let found = pc.look(&old_pc).remove(0);
    assert_eq!(found.game, CLOUD_GAME);
    let report = pc.ludusavi.restore_from(&old_pc, CLOUD_GAME, &found.id);
    assert_eq!(pc.read_cloud_save(), "cloud 1");
    let undo = report.unwrap().undo_id.unwrap();
    pc.ludusavi.restore(CLOUD_GAME, &undo).unwrap();
    assert_eq!(pc.read_cloud_save(), "cloud 2, never backed up");
}

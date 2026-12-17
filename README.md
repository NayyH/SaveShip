# SaveShip

A Windows app that backs up your PC game saves and shows them as a poster library. Every restore backs up the current save first, so it can be undone.

- Backs up a game about 15 seconds after it closes, and everything once a day if you turn that on
- Looks for a game's saves in every place Ludusavi knows. On the game's page you can change those, or add your own: a folder, a file or a registry key, with Ludusavi's `<winDocuments>`, `*` and so on
- Finds your installed games by itself, to notice when they close. If it misses one, choose its program on the game's page, or while adding the game
- Keeps running next to the clock when you close the window. Right-click its icon to quit
- Keeps every backup in one folder: `SaveShip` in your Documents, or another one you choose or type next to "Back up to". Backups you already made stay in the old folder
- Restores from any other folder with SaveShip or Ludusavi backups, such as one from an old PC. "Restore" at the top does this for several games, and "Restore" on a game's page for just that one
- Asks before every restore, and before backing up every game, and shows how far it is in a green bar
- Can export all backups to one zip file, in Settings. Unzip it before you restore from it
- Sorts your games by newest backup, size or name, and can show them as a text-only list
- Backs up, restores or excludes a game when you right-click it, or with the buttons in the text-only list
- Can exclude games you don't want to back up, which also moves their backups to the Recycle Bin. Can also exclude games whose platform already keeps their saves in its cloud. That only counts for a copy installed with that platform, such as one in Steam's `steamapps` folder that Steam has synced. Their backups stay. Excluded games are hidden until you turn on "Show Excluded Games". "Back up now" still works on them, and a restore still backs up the current save first

Some posters aren't on Steam. To find those too, get a free API key at https://www.steamgriddb.com/profile/preferences/api and paste it in Settings.

## Restoring from another folder

SaveShip first shows what it found, where the saves would go, and whether they replace a current save. The folder you choose is only read. The current saves are backed up into SaveShip's own folder, so Undo works here too.

Saves always go back to the exact place they came from. SaveShip refuses a backup if that place belongs to another Windows user, is on a drive this PC doesn't have, or isn't on Windows at all.

## Run it

You need Rust, Node.js, and Microsoft C++ Build Tools. The commands use `npm.cmd` because Windows PowerShell blocks plain `npm` by default.

```powershell
npm.cmd install
npm.cmd run setup      # fetches and verifies the bundled Ludusavi
npm.cmd run tauri dev
```

## Make the installer

```powershell
npm.cmd run tauri build
```

The last lines it prints say where the installer is. To change the icon, edit `src-tauri/icons/icon.svg` and run `npm.cmd run tauri icon src-tauri/icons/icon.svg`. That also makes `ios` and `android` folders, which you can delete.

## Where things are

- `src/`: the React interface
- `src-tauri/src/ludusavi.rs`: runs Ludusavi and reads its JSON
- `src-tauri/src/library.rs`: scans, and builds the list the grid shows
- `src-tauri/src/backups.rs`: backs up, and restores safely
- `src-tauri/src/recycle_bin.rs`: moves backups to the Recycle Bin
- `src-tauri/src/other_folders.rs`: restores from a folder you choose
- `src-tauri/src/save_folders.rs`: sums up a game's save files as a few folders
- `src-tauri/src/custom_games.rs`: games added by hand, and changed save locations
- `src-tauri/src/locations.rs`: how save locations are written, and which ones are refused
- `src-tauri/src/cloud_games.rs`: works out which games the cloud setting leaves out
- `src-tauri/src/find_programs.rs`: finds the installed games and their programs
- `src-tauri/src/running_games.rs`: works out which games are running
- `src-tauri/src/running_programs.rs`: the list to choose a program from
- `src-tauri/src/export.rs`: exports the backups to a zip file
- `src-tauri/src/auto_backup.rs`: backs up after a game closes, and once a day
- `src-tauri/src/tray.rs`: the icon next to the clock
- `src-tauri/src/taskbar_icon.rs`: makes the taskbar show the right icon, also after an update
- `src-tauri/src/settings.rs`: the settings file
- `src-tauri/src/posters.rs`: downloads and caches posters
- `src-tauri/src/lib.rs`: connects all of this to React

Run the Rust tests with `cargo test` inside `src-tauri`. They only use fake saves in a temp folder.

To try the app itself on fake saves, set `SAVESHIP_DATA_DIR` to an empty folder before `npm.cmd run tauri dev`. Put a `ludusavi/config.yaml` in it with `manifest: { enable: false }` and your fake games under `customGames`. The default backup folder is then made in `fake-documents`, next to that folder, instead of your real Documents.

Don't run a development build and the installed app on your real saves at the same time. They share the same settings.

SaveShip uses [Ludusavi](https://github.com/mtkennerly/ludusavi) (MIT license) to find saves.
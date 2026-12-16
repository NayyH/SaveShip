# SaveShip

A Windows app that backs up your PC game saves and shows them as a poster library. Every restore backs up the current save first, so it can be undone.

- Backs up a game about 15 seconds after it closes, and everything once a day if you turn that on
- Keeps running next to the clock when you close the window. Right-click its icon to quit
- Keeps every backup in one folder: `SaveShip` in your Documents, or another one you choose in Settings
- Filters and sorts your games, and can show them as a text-only list
- Can leave out games that already have cloud saves. They stay in the library, "Back up now" still works on them, and a restore still backs up the current save first

Some posters aren't on Steam. To find those too, get a free API key at https://www.steamgriddb.com/profile/preferences/api and paste it in Settings.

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
- `src-tauri/src/save_folders.rs`: sums up a game's save files as a few folders
- `src-tauri/src/custom_games.rs`: games added by hand
- `src-tauri/src/cloud_games.rs`: works out which games the cloud setting leaves out
- `src-tauri/src/running_games.rs`: works out which games are running
- `src-tauri/src/auto_backup.rs`: backs up after a game closes, and once a day
- `src-tauri/src/tray.rs`: the icon next to the clock
- `src-tauri/src/settings.rs`: the settings file
- `src-tauri/src/posters.rs`: downloads and caches posters
- `src-tauri/src/lib.rs`: connects all of this to React

Run the Rust tests with `cargo test` inside `src-tauri`. They only use fake saves in a temp folder.

To try the app itself on fake saves, set `SAVESHIP_DATA_DIR` to an empty folder before `npm.cmd run tauri dev`. Put a `ludusavi/config.yaml` in it with `manifest: { enable: false }` and your fake games under `customGames`. The default backup folder is then made in `fake-documents`, next to that folder, instead of your real Documents.

Don't run a development build and the installed app on your real saves at the same time. They share the same settings.

SaveShip uses [Ludusavi](https://github.com/mtkennerly/ludusavi) (MIT license) to find saves.
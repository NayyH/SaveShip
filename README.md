# ![Logo](assets/icon.svg) SaveShip
SaveShip is a Windows app for backing up your PC game saves,
shown as a poster library of your games.
It's built on [Ludusavi](https://github.com/mtkennerly/ludusavi),
which does all the work of finding, backing up and restoring saves.

## Features
* Backs up a game automatically shortly after you close it,
  and everything once a day if you turn that on.
* Shows your games as a poster grid, or as a plain list,
  sorted by newest backup, size or name.
* Every restore backs up the current save first, so it can be undone.
* Restores from any folder of SaveShip or Ludusavi backups,
  such as one copied from an old PC.
* Finds saves of games that aren't from a store,
  including the folders used by common Steam emulators.
* Lets you add your own games and save locations
  (folders, files or registry keys).
* Can skip games whose saves are already synced by their store's cloud.
* Exports all your backups to a single zip file.
* Runs quietly next to the clock.

## Built on Ludusavi
SaveShip is a front end for [Ludusavi](https://github.com/mtkennerly/ludusavi).
A copy of Ludusavi comes with the installer, and SaveShip runs it for everything:

* **Scanning:** Ludusavi's `backup --preview` finds which games are on your PC and where their saves are.
* **Backing up:** Ludusavi's `backup` copies the saves.
* **Restoring:** Ludusavi's `restore` puts them back, after a preview of what will change.
* **Game data:** the [Ludusavi Manifest](https://github.com/mtkennerly/ludusavi-manifest)
  tells it where the saves of more than 19,000 games are kept.
  The data comes mainly from [PCGamingWiki](https://www.pcgamingwiki.com/wiki/Home),
  so if a game's saves are missing, please fix them on the wiki
  and Ludusavi and SaveShip will both pick it up.

Because the backups are in Ludusavi's own format,
you can restore them with Ludusavi itself, and SaveShip can restore backups made by Ludusavi.

What SaveShip adds on top is the library, the posters,
backing up when a game closes, and undo for every restore.

## Installation
Download `SaveShip_x.y.z_x64-setup.exe` from the
[releases page](https://github.com/NayyH/SaveShip/releases) and run it.
SaveShip is for Windows only.

Note:

* Windows may show a popup that says "Windows protected your PC",
  because it does not recognize the program's publisher.
  Click "More info" and then "Run anyway" to install it.

## Usage
* SaveShip finds your games on its first start. Click a poster to open the game's page,
  where you can back it up, restore it, or change where its saves are.
* Right-click a poster to back up, restore or exclude that game.
* "Restore" at the top restores several games at once, from SaveShip's folder or any other.
* Backups go to `SaveShip` in your Documents. You can choose another folder in Settings.
* Closing the window keeps SaveShip running next to the clock. Right-click its icon to quit.
* Some posters aren't on Steam. To find those too, get a free
  [SteamGridDB API key](https://www.steamgriddb.com/profile/preferences/api)
  and paste it in Settings.

## Development
You need [Rust](https://www.rust-lang.org/tools/install),
[Node.js](https://nodejs.org), and the
[Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools).

```powershell
npm.cmd install
npm.cmd run setup      # downloads and checks the bundled Ludusavi
npm.cmd run tauri dev
```

* Build the installer with `npm.cmd run tauri build`.
* Run the tests with `cargo test` in `src-tauri`, and `npm.cmd test`.
* To make a release, update the version in `package.json`, `src-tauri/Cargo.toml`
  and `src-tauri/tauri.conf.json`, add it to [CHANGELOG.md](CHANGELOG.md),
  then push a tag such as `v1.0.0`.
  GitHub Actions builds the installer and publishes the release.

## Credits
SaveShip would not exist without [Ludusavi](https://github.com/mtkennerly/ludusavi)
by [mtkennerly](https://github.com/mtkennerly), used under the MIT license.
Posters come from [Steam](https://store.steampowered.com)
and [SteamGridDB](https://www.steamgriddb.com).

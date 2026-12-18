import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { About } from "./About";
import { AddGame } from "./AddGame";
import * as api from "./api";
import type { Backup, FolderContents, FoundBackup, Game, Library } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { ExclusionQueue } from "./exclusions";
import { hasSaves, isLeftOut, searchAndSort, SORT_LABELS, type Sort } from "./filters";
import { countGames, formatBytes, formatDate } from "./format";
import { GameCard, GameRow } from "./GameCard";
import { GameDetails } from "./GameDetails";
import { GameMenu, type GameActions } from "./GameMenu";
import { LocationsDialog } from "./LocationsDialog";
import { ProgramDialog } from "./ProgramDialog";
import { ProgressBar, toPercent, type Progress } from "./ProgressBar";
import { RenameDialog } from "./RenameDialog";
import { RestoreDialog } from "./RestoreDialog";
import { SettingsDialog } from "./SettingsDialog";
import { usePosters } from "./usePosters";
import { useSaved } from "./useSaved";
import { ViewBar } from "./ViewBar";
import "./App.css";

const NO_GAMES: Game[] = [];
const SORTS = Object.keys(SORT_LABELS) as Sort[];
/** How long a short message stays in the top bar. */
const MESSAGE_MS = 6000;

interface Notice {
  text: string;
  /** More about it, one line each. */
  lines?: string[];
  error?: boolean;
  action?: { label: string; run: () => void };
}

/** A restore to warn about. Without a backup, a folder is chosen next. */
interface PlannedRestore {
  game?: Game;
  backup?: Backup;
  /** Lets the user pick another backup in the warning. */
  canPick?: boolean;
}

interface RestoreChoice {
  name: string;
  id: string;
  /** Where the backup is, if not in SaveShip's own backup folder. */
  folder?: string;
  when?: string;
}

export default function App() {
  const [library, setLibrary] = useState<Library | null>(null);
  const [scanning, setScanning] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  /** Work that runs while the window stays usable, newest last. */
  const [working, setWorking] = useState<string[]>([]);
  /** Shows the green bar during a backup or a restore. */
  const [progress, setProgress] = useState<Progress | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [search, setSearch] = useState("");

  const [sort, setSort] = useSaved("sort", SORTS, "name");
  const [view, setView] = useSaved("view", ["grid", "list"], "grid");
  const [excluded, setExcluded] = useSaved("excluded", ["hide", "show"], "hide");
  const [openGame, setOpenGame] = useState<string | null>(null);
  const [addingGame, setAddingGame] = useState(false);
  /** The game to change the save locations of. */
  const [locationsFor, setLocationsFor] = useState<string | null>(null);
  /** The number of backups each game keeps, while asking whether to back up every game. */
  const [askingBackUpAll, setAskingBackUpAll] = useState<{ keepBackups: number } | null>(null);
  /** What to restore, while warning about it. */
  const [askingRestore, setAskingRestore] = useState<PlannedRestore | null>(null);
  /** The game that was right-clicked, and where. */
  const [menu, setMenu] = useState<{ name: string; x: number; y: number } | null>(null);
  /** The game to exclude, while warning that its backups are removed. */
  const [askingExclude, setAskingExclude] = useState<Game | null>(null);
  /** The game added by hand to remove, while asking first. */
  const [askingRemove, setAskingRemove] = useState<Game | null>(null);
  /** The game to give another name. */
  const [renameFor, setRenameFor] = useState<string | null>(null);
  /** The game to choose a program for. */
  const [programFor, setProgramFor] = useState<string | null>(null);
  /** What was found in a folder to restore from, until the user confirms or cancels. */
  const [found, setFound] = useState<{ contents: FolderContents; onlyGame?: string } | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [showAbout, setShowAbout] = useState(false);

  // Exclude and Include show at once, and are saved in the background. See exclusions.ts.
  const [exclusionChanges, setExclusionChanges] = useState(0);
  const queue = useRef<ExclusionQueue | null>(null);
  queue.current ??= new ExclusionQueue(
    api.setExcluded,
    () => setExclusionChanges((count) => count + 1),
    (names, reason) =>
      setNotice({ error: true, text: `Couldn't save the change to ${names.join(", ")}. ${reason}` }),
  );
  const exclusions = queue.current;

  const games = useMemo(() => {
    const fromLibrary = library?.games ?? NO_GAMES;
    return fromLibrary.map((game) => {
      const excluded = exclusions.isExcluded(game.name, game.excluded);
      return excluded === game.excluded ? game : { ...game, excluded };
    });
    // `exclusionChanges` isn't read, but a change to it means the queue changed.
  }, [library, exclusions, exclusionChanges]);

  useEffect(() => {
    if (library) exclusions.settle(library.games);
  }, [library, exclusions]);

  const listView = view === "list";
  // The list is text only, so it doesn't look for posters either.
  const { posters, reload: reloadPoster, retryMissing } = usePosters(listView ? NO_GAMES : games);

  const refresh = useCallback(async () => {
    const next = await api.getLibrary();
    setLibrary(next);
    return next;
  }, []);

  /** Finds the games' programs in the background. Only automatic backups depend on it. */
  const findPrograms = useCallback(async () => {
    try {
      await api.findPrograms();
      await refresh();
    } catch (reason) {
      console.error("Looking for programs failed:", reason);
    }
  }, [refresh]);

  const scan = useCallback(async () => {
    setScanning(true);
    try {
      await api.scanLibrary();
      await refresh();
      void findPrograms();
    } catch (reason) {
      setNotice({
        error: true,
        text: `The scan didn't finish. ${reason} If this is the first scan, check your internet connection.`,
      });
    } finally {
      setScanning(false);
    }
  }, [refresh, findPrograms]);

  // Show the last scan right away, then look for changes.
  // StrictMode runs effects twice in development. The ref keeps it to one scan.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    refresh()
      .catch((reason) => setNotice({ error: true, text: String(reason) }))
      .finally(() => void scan());
  }, [refresh, scan]);

  // Games are also backed up in the background, after they close.
  useEffect(() => {
    const stop = api.onBackgroundBackup((backup) => {
      setNotice(backup);
      void refresh().catch(() => undefined);
    });
    return () => void stop.then((stop) => stop());
  }, [refresh]);

  // A game can also turn up in the background, when it first saves in an emulator folder.
  useEffect(() => {
    const stop = api.onLibraryChanged(() => void refresh().catch(() => undefined));
    return () => void stop.then((stop) => stop());
  }, [refresh]);

  // Good news goes away by itself. Problems stay, and so does a way to undo.
  useEffect(() => {
    if (!notice || notice.error || notice.action) return;
    const timer = setTimeout(() => setNotice(null), MESSAGE_MS);
    return () => clearTimeout(timer);
  }, [notice]);

  /** Runs one action, shows its result, and updates the grid. */
  async function perform(label: string, action: () => Promise<Notice>) {
    setBusy(label);
    setNotice(null);
    try {
      const result = await action();
      await refresh();
      setNotice(result);
    } catch (reason) {
      setNotice({ error: true, text: String(reason) });
      await refresh().catch(() => undefined);
    } finally {
      setBusy(null);
      setProgress(null);
    }
  }

  /** Runs work in the background. Says what is going on, but nothing has to wait for it. */
  async function inBackground(label: string, work: () => Promise<Notice | null>) {
    setWorking((labels) => [...labels, label]);
    try {
      const result = await work();
      if (result) setNotice(result);
    } catch (reason) {
      setNotice({ error: true, text: String(reason) });
    } finally {
      setWorking((labels) => {
        const index = labels.indexOf(label);
        return index < 0 ? labels : [...labels.slice(0, index), ...labels.slice(index + 1)];
      });
    }
  }

  async function chooseBackupFolder(): Promise<boolean> {
    const folder = await api.pickFolder("Choose where to keep your backups");
    return folder !== null && saveBackupFolder(folder);
  }

  /** Backups that were already made stay where they are. */
  async function saveBackupFolder(folder: string): Promise<boolean> {
    const before = library?.backupFolder;
    let saved = false;
    await perform("Opening the backup folder…", async () => {
      await api.setBackupFolder(folder);
      saved = true;
      // Rust tidies up a typed folder, so show what was really saved.
      const { backupFolder } = await api.getSettings();
      const moved = before && before !== backupFolder;
      return {
        text:
          `Backups will be kept in ${backupFolder}.` +
          (moved ? ` Backups you already made stay in ${before}.` : ""),
      };
    });
    // Compares the saves with the backups in the new folder.
    if (saved) void scan();
    return saved;
  }

  /** The same from the settings screen, which shows errors by itself. */
  async function changeBackupFolder() {
    const folder = await api.pickFolder("Choose where to keep your backups");
    if (!folder) return;
    await api.setBackupFolder(folder);
    await refresh();
    void scan();
  }

  async function askBackUpAll() {
    if (!library?.backupFolder && !(await chooseBackupFolder())) return;
    try {
      setAskingBackUpAll(await api.getSettings());
    } catch (reason) {
      setNotice({ error: true, text: String(reason) });
    }
  }

  async function backUp(name?: string) {
    if (!library?.backupFolder && !(await chooseBackupFolder())) return;
    setProgress("unknown");
    await perform(name ? `Backing up ${name}…` : "Checking which saves changed…", async () => {
      const report = await api.backUp(name, (done) => {
        setBusy("Backing up every game…");
        setProgress(done);
      });
      if (report.failed.length > 0) {
        return {
          error: true,
          text: `Couldn't fully back up ${report.failed.join(", ")}. Close the game and try again.`,
        };
      }
      if (name) {
        if (report.backedUp.length > 0) return { text: `Backed up ${name}.` };
        return report.unchanged.length > 0
          ? { text: `${name} hasn't changed since its last backup.` }
          : { error: true, text: `No saves of ${name} were found to back up.` };
      }
      const unchanged = report.unchanged.length;
      const skipped = report.skipped.length;
      return {
        text:
          `Backed up ${countGames(report.backedUp.length)}.` +
          (unchanged > 0 ? ` ${countGames(unchanged)} had no changes.` : "") +
          (skipped > 0 ? ` ${countGames(skipped)} excluded.` : ""),
      };
    });
  }

  /** Asks for a folder and shows its backups. Nothing is restored yet. */
  async function chooseRestoreFolder(onlyGame?: string) {
    if (!library?.backupFolder && !(await chooseBackupFolder())) return;
    const folder = await api.pickFolder("Choose a folder to restore from");
    if (!folder) return;
    setBusy("Looking for backups in that folder…");
    setNotice(null);
    try {
      setFound({ contents: await api.lookInFolder(folder, onlyGame), onlyGame });
    } catch (reason) {
      setNotice({ error: true, text: String(reason) });
    } finally {
      setBusy(null);
    }
  }

  function restoreFound(backups: FoundBackup[]) {
    const folder = found?.contents.folder;
    setFound(null);
    void restore(backups.map(({ game, id, when }) => ({ name: game, id, when, folder })));
  }

  /** Restores one game or several. If one fails, the others still go ahead. */
  async function restore(choices: RestoreChoice[], undoing = false) {
    setProgress("unknown");
    await perform("Backing up your current save, then restoring…", async () => {
      const undo: RestoreChoice[] = [];
      const problems: RestoreProblem[] = [];
      for (const [index, { name, id, folder }] of choices.entries()) {
        if (choices.length > 1) {
          setBusy(`Restoring ${index + 1} of ${choices.length}: ${name}…`);
          setProgress(index / choices.length);
        }
        try {
          const { undoId, complete } = await api.restoreBackup(name, id, folder);
          if (undoId) undo.push({ name, id: undoId });
          if (!complete) {
            const text = "Some files couldn't be restored. Close the game, then try again or undo.";
            problems.push({ name, text });
          }
        } catch (reason) {
          problems.push({ name, text: String(reason) });
        }
      }
      if (choices.length > 1) setProgress(1);
      const run = () => void restore(undo, !undoing);
      const action = undo.length > 0 ? { label: undoing ? "Redo" : "Undo", run } : undefined;
      return { ...describeRestore(choices, problems, undoing), action };
    });
  }

  async function gameAdded(name: string) {
    setAddingGame(false);
    setOpenGame(name);
    await locationsSaved(name, "Game added.");
    void findPrograms();
  }

  /** The new locations are saved already. This looks for saves in them, in the background. */
  const locationsSaved = (name: string, done: string) =>
    inBackground(`Looking for saves of ${name}…`, async () => {
      await api.rescanGame(name);
      const game = (await refresh()).games.find((game) => game.name === name);
      return {
        text:
          game && hasSaves(game)
            ? `${done} ${name} has ${formatBytes(game.saveBytes)} of saves.`
            : `${done} No saves of ${name} were found yet.`,
      };
    });

  const setProgram = (name: string, program: string | null) =>
    perform("Saving…", async () => {
      await api.setProgram(name, program);
      return {
        text: program
          ? `SaveShip will back up ${name} after that program closes.`
          : "SaveShip will look for the program by itself again.",
      };
    });

  async function exportBackups() {
    const today = new Date().toLocaleDateString("sv"); // Sweden writes 2026-12-31.
    const file = await api.pickZipToSave(`SaveShip backups ${today}.zip`);
    if (!file) return;
    setShowSettings(false);
    setProgress("unknown");
    await perform("Exporting your backups…", async () => {
      const count = await api.exportBackups(file, setProgress);
      return {
        text: `Exported the backups of ${countGames(count)} to ${file}. To restore from it, unzip it first.`,
      };
    });
  }

  /** Backs up a game again. Shows at once, and is saved in the background. */
  function include(name: string) {
    void exclusions.choose(name, false);
    setNotice({ text: `${name} will be backed up again.` });
  }

  /**
   * Stops backing up a game. Shows at once, and is saved in the background, so the next game
   * can be excluded right away. Its backups then go to the Recycle Bin, also in the background.
   */
  function exclude({ name, backups }: Game) {
    const saved = exclusions.choose(name, true);
    let text = `${name} is excluded now.`;
    if (excluded === "hide") {
      // The game is hidden now, so its window would show a game that isn't there.
      setOpenGame((open) => (open === name ? null : open));
      text += " To see the game again, turn on “Show Excluded Games”.";
    }
    if (backups.length === 0) {
      setNotice({ text, action: { label: "Undo", run: () => include(name) } });
      return;
    }
    // Undo can't bring the backups back, so it isn't offered here.
    setNotice({ text });
    void inBackground(`Moving the backups of ${name} to the Recycle Bin…`, async () => {
      // Only once it is really excluded, and if it wasn't included again meanwhile.
      if (!(await saved)) return null;
      try {
        await api.removeBackups(name);
      } catch (reason) {
        throw `${name} is excluded, but its backups couldn't be removed. ${reason}`;
      } finally {
        await refresh().catch(() => undefined);
      }
      return { text: `${name} is excluded. Its backups are in the Recycle Bin.` };
    });
  }

  /** What the right-click menu and the text-only list can do with a game. */
  const actionsFor = (game: Game): GameActions => ({
    onBackUp: () => void backUp(game.name),
    onRestore: () => setAskingRestore({ game, backup: game.backups[0], canPick: true }),
    onToggleExcluded: () => {
      if (game.excluded) include(game.name);
      else if (game.backups.length > 0) setAskingExclude(game);
      else exclude(game);
    },
    onRemove: game.addedByHand ? () => setAskingRemove(game) : undefined,
  });

  /** Takes out a game added by hand. Its saves stay, its backups go to the Recycle Bin. */
  const removeGame = ({ name, backups }: Game) =>
    perform("Removing the game…", async () => {
      await api.removeGame(name);
      setOpenGame(null);
      return {
        text:
          `Removed ${name}.` + (backups.length > 0 ? " Its backups are in the Recycle Bin." : ""),
      };
    });

  const setPoster = (game: Game, image: string | null) =>
    perform("Saving the poster…", async () => {
      await api.setOwnPoster(game.name, image);
      await reloadPoster(game);
      return { text: image ? "Poster changed." : "Your image was removed." };
    });

  async function choosePoster(game: Game) {
    const image = await api.pickImage();
    if (image) await setPoster(game, image);
  }

  function openDetails(name: string) {
    setNotice(null);
    setOpenGame(name);
  }

  const backupsKnown = !library?.backupProblem;
  const matching = searchAndSort(games, search, sort);
  const visible = excluded === "show" ? matching : matching.filter((game) => !isLeftOut(game));
  const hiddenMatches = matching.length - visible.length;
  const anyAddedByHand = visible.some((game) => game.addedByHand);
  const excludedCount = games.filter(isLeftOut).length;
  const totalBytes = games.reduce((sum, game) => sum + game.saveBytes, 0);
  const selected = games.find((game) => game.name === openGame);
  const menuGame = games.find((game) => game.name === menu?.name);

  const busyText =
    busy && typeof progress === "number" ? `${busy} ${toPercent(progress)}%` : busy;
  const workingText = working.length > 0 ? working[working.length - 1] : null;

  /** Good news, shown in place of the number of games. Only problems get a box. */
  const message = !busyText && !selected && notice && !notice.error ? notice : null;

  const noticeBox = notice && (
    <div className={notice.error ? "notice error" : "notice"} role={notice.error ? "alert" : "status"}>
      <button
        className="icon-button dismiss"
        aria-label="Dismiss"
        title="Dismiss"
        onClick={() => setNotice(null)}
      >
        ×
      </button>
      <span className="selectable">{notice.text}</span>
      {notice.lines?.map((line) => (
        <span key={line} className="selectable">
          {line}
        </span>
      ))}
      {notice.action && (
        <div className="actions">
          <button onClick={notice.action.run}>{notice.action.label}</button>
        </div>
      )}
    </div>
  );

  return (
    <>
      <header>
        <h1>SaveShip</h1>
        <p className="summary" role="status">
          <span title={message?.text}>
            {busyText ??
              message?.text ??
              workingText ??
              (scanning
                ? "Scanning for saves…"
                : library &&
                  (visible.length < games.length ? `${visible.length} of ` : "") +
                    `${countGames(games.length)}, ${formatBytes(totalBytes)}`)}
          </span>
          {message?.action && (
            <button onClick={message.action.run}>{message.action.label}</button>
          )}
        </p>
        <input
          type="search"
          placeholder="Search games"
          aria-label="Search games"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />

        <button
          className="primary"
          onClick={() => void askBackUpAll()}
          disabled={busy !== null || games.length === 0}
        >
          Back up
        </button>
        <button onClick={() => setAskingRestore({})} disabled={busy !== null || !library}>
          Restore
        </button>
        <button onClick={() => setAddingGame(true)} disabled={busy !== null}>
          Add game
        </button>
        <button onClick={() => void scan()} disabled={scanning || busy !== null}>
          Rescan
        </button>
        <button
          className="icon-button"
          aria-label="Settings"
          title="Settings"
          onClick={() => setShowSettings(true)}
        >
          <Gear />
        </button>
        <ViewBar
          backupFolder={library?.backupFolder ?? null}
          canChangeFolder={library !== null && busy === null}
          onBackupFolder={(folder) => void saveBackupFolder(folder)}
          onChooseFolder={() => void chooseBackupFolder()}
          sort={sort}
          listView={listView}
          showExcluded={excluded === "show"}
          onSort={setSort}
          onListView={(on) => setView(on ? "list" : "grid")}
          onShowExcluded={(on) => setExcluded(on ? "show" : "hide")}
        />
        {!selected && notice?.error && noticeBox}
      </header>

      <main>
        {library?.backupProblem ? (
          <div className="notice error" role="alert">
            <span className="selectable">{library.backupProblem}</span>
            <div className="actions">
              <button onClick={() => void refresh()}>Try again</button>
              <button onClick={() => void chooseBackupFolder()}>Choose another folder</button>
            </div>
          </div>
        ) : (
          library &&
          !library.backupFolder && (
            <div className="notice">
              Choose a folder for your backups. Until then, nothing is backed up.
              <div className="actions">
                <button
                  className="primary"
                  onClick={() => void chooseBackupFolder()}
                  disabled={busy !== null}
                >
                  Choose folder
                </button>
              </div>
            </div>
          )
        )}
        {library?.incomplete && (
          <div className="notice">
            Ludusavi couldn't read some games' saves, so a few sizes may be wrong.
          </div>
        )}

        {games.length === 0 && scanning && (
          <div className="empty">
            <h2>Looking for your saves</h2>
            <p>The first scan also downloads Ludusavi's game list, so it can take a minute.</p>
          </div>
        )}
        {games.length === 0 && !scanning && library?.scanned && (
          <div className="empty">
            <h2>No saves found</h2>
            <p>Play a game so it creates a save and press Rescan, or add a game by hand.</p>
          </div>
        )}
        {games.length > 0 && visible.length === 0 && (
          <div className="empty">
            {hiddenMatches > 0 ? (
              <>
                <h2>Only excluded games match</h2>
                <button onClick={() => setExcluded("show")}>Show Excluded Games</button>
              </>
            ) : (
              <>
                <h2>No games match</h2>
                <button onClick={() => setSearch("")}>Clear search</button>
              </>
            )}
          </div>
        )}

        <ul className={listView ? "list" : "grid"}>
          {visible.map((game) => {
            const shared = {
              game,
              backupsKnown,
              onOpen: () => openDetails(game.name),
              onContextMenu: (event: MouseEvent) => {
                event.preventDefault();
                setMenu({ name: game.name, x: event.clientX, y: event.clientY });
              },
            };
            return listView ? (
              <GameRow
                key={game.name}
                {...shared}
                busy={busy !== null}
                actions={actionsFor(game)}
                roomToRemove={anyAddedByHand}
              />
            ) : (
              <GameCard key={game.name} {...shared} poster={posters[game.name]} />
            );
          })}
        </ul>
      </main>

      {menu && menuGame && (
        <GameMenu
          key={`${menu.name} ${menu.x} ${menu.y}`}
          {...menu}
          {...actionsFor(menuGame)}
          game={menuGame}
          busy={busy !== null}
          onClose={() => setMenu(null)}
        />
      )}
      {selected && (
        <GameDetails
          key={selected.name}
          game={selected}
          poster={posters[selected.name]}
          showPoster={!listView}
          busy={busyText}
          working={workingText}
          notice={noticeBox}
          onBackUp={() => void backUp(selected.name)}
          onRestore={(backup) => setAskingRestore({ game: selected, backup })}
          onRestoreFromFolder={() => setAskingRestore({ game: selected })}
          onEditLocations={() => setLocationsFor(selected.name)}
          onToggleExcluded={actionsFor(selected).onToggleExcluded}
          onRemove={actionsFor(selected).onRemove}
          onRename={() => setRenameFor(selected.name)}
          onOpenFolder={(path) =>
            void api.openFolder(path).catch((reason) => setNotice({ error: true, text: String(reason) }))
          }
          onChooseProgram={() => setProgramFor(selected.name)}
          onForgetProgram={() => void setProgram(selected.name, null)}
          onChoosePoster={() => void choosePoster(selected)}
          onRemovePoster={() => void setPoster(selected, null)}
          onClose={() => setOpenGame(null)}
        />
      )}
      {addingGame && (
        <AddGame
          knownNames={games.map((game) => game.name)}
          onAdded={(name) => void gameAdded(name)}
          onClose={() => setAddingGame(false)}
        />
      )}
      {locationsFor !== null && (
        <LocationsDialog
          game={locationsFor}
          onSaved={() => {
            setLocationsFor(null);
            void locationsSaved(locationsFor, "Save locations changed.");
          }}
          onClose={() => setLocationsFor(null)}
        />
      )}
      {askingBackUpAll && (
        <ConfirmDialog
          title="Back up every game?"
          onCancel={() => setAskingBackUpAll(null)}
          onContinue={() => {
            setAskingBackUpAll(null);
            void backUp();
          }}
        >
          <p className="selectable">
            This makes new backups in {library?.backupFolder}. Your current saves stay as they are.
          </p>
          <p>
            Only the newest {askingBackUpAll.keepBackups} backups of each game are kept, so older
            ones may be deleted.
          </p>
          {excludedCount > 0 && <p>Excluded: {countGames(excludedCount)}.</p>}
        </ConfirmDialog>
      )}
      {askingExclude && (
        <ConfirmDialog
          title={`Exclude ${askingExclude.name}?`}
          onCancel={() => setAskingExclude(null)}
          onContinue={() => {
            setAskingExclude(null);
            exclude(askingExclude);
          }}
        >
          <p>
            It won't be backed up anymore, and all its backups ({askingExclude.backups.length}) are
            moved to the Recycle Bin.
          </p>
          {hasSaves(askingExclude) ? (
            <p>Your current save stays as it is.</p>
          ) : (
            <p>
              <strong>This game has no save on this PC, so these backups are the only copy.</strong>
            </p>
          )}
        </ConfirmDialog>
      )}
      {renameFor !== null && (
        <RenameDialog
          name={renameFor}
          onRenamed={(name) => {
            setRenameFor(null);
            setOpenGame(name);
            void perform("Saving…", async () => ({ text: `Renamed ${renameFor} to ${name}.` }));
          }}
          onClose={() => setRenameFor(null)}
        />
      )}
      {askingRemove && (
        <ConfirmDialog
          title={`Remove ${askingRemove.name}?`}
          onCancel={() => setAskingRemove(null)}
          onContinue={() => {
            setAskingRemove(null);
            void removeGame(askingRemove);
          }}
        >
          <p>SaveShip forgets this game and stops backing it up. Its saves stay where they are.</p>
          {askingRemove.backups.length > 0 && (
            <p>Its backups ({askingRemove.backups.length}) are moved to the Recycle Bin.</p>
          )}
          {askingRemove.backups.length > 0 && !hasSaves(askingRemove) && (
            <p>
              <strong>This game has no save on this PC, so these backups are the only copy.</strong>
            </p>
          )}
        </ConfirmDialog>
      )}
      {askingRestore && (
        <RestoreWarning
          {...askingRestore}
          onPick={(backup) => setAskingRestore({ ...askingRestore, backup })}
          onCancel={() => setAskingRestore(null)}
          onContinue={() => {
            const { game, backup } = askingRestore;
            setAskingRestore(null);
            if (game && backup) void restore([{ name: game.name, id: backup.id, when: backup.when }]);
            else void chooseRestoreFolder(game?.name);
          }}
        />
      )}
      {programFor !== null && (
        <ProgramDialog
          game={programFor}
          onChoose={(program) => {
            setProgramFor(null);
            void setProgram(programFor, program);
          }}
          onClose={() => setProgramFor(null)}
        />
      )}
      {found && (
        <RestoreDialog
          {...found}
          games={games}
          onRestore={restoreFound}
          onClose={() => setFound(null)}
        />
      )}
      {showSettings && (
        <SettingsDialog
          onChooseFolder={changeBackupFolder}
          canExport={busy === null}
          onExport={() => void exportBackups()}
          onKeyChanged={retryMissing}
          onCloudChanged={() => void refresh().catch(() => undefined)}
          onEmulatorFoldersChanged={() => void scan()}
          onShowAbout={() => setShowAbout(true)}
          onClose={() => setShowSettings(false)}
        />
      )}
      {showAbout && <About onClose={() => setShowAbout(false)} />}
      {progress !== null && <ProgressBar progress={progress} label={busy ?? "Working…"} />}
    </>
  );
}

/** Without a game, several games are restored. */
interface RestoreWarningProps extends PlannedRestore {
  onPick: (backup: Backup) => void;
  onContinue: () => void;
  onCancel: () => void;
}

/** Says what a restore overwrites, before anything else happens. */
function RestoreWarning(props: RestoreWarningProps) {
  const { game, backup, canPick, onPick, onContinue, onCancel } = props;
  if (!game) {
    return (
      <ConfirmDialog title="Restore saves?" onContinue={onContinue} onCancel={onCancel}>
        <p>
          Restoring overwrites the current save of every game you choose. Each one is backed up
          first, so you can undo this.
        </p>
        <p>Next, choose the folder with your backups, and then the games.</p>
      </ConfirmDialog>
    );
  }
  const title = backup
    ? `Restore the save from ${formatDate(backup.when)}?`
    : `Restore ${game.name}?`;
  return (
    <ConfirmDialog title={title} onContinue={onContinue} onCancel={onCancel}>
      {canPick && game.backups.length > 1 && (
        <label className="choose-backup">
          Backup
          <select
            value={backup?.id}
            onChange={(event) => {
              const picked = game.backups.find(({ id }) => id === event.target.value);
              if (picked) onPick(picked);
            }}
          >
            {game.backups.map(({ id, when, comment }) => (
              <option key={id} value={id}>
                {formatDate(when)}
                {comment && ` · ${comment}`}
              </option>
            ))}
          </select>
        </label>
      )}
      {hasSaves(game) ? (
        <p>
          This overwrites your current save of {game.name}. It is backed up first, so you can undo
          this. Close the game before you continue.
        </p>
      ) : (
        <p>{game.name} has no save on this PC right now, so nothing is overwritten.</p>
      )}
      {game.saveFolders.length > 0 && (
        <ul className="rows">
          {game.saveFolders.map((folder) => (
            <li key={folder}>
              <span className="grow selectable">{folder}</span>
            </li>
          ))}
        </ul>
      )}
      {!backup && <p>Next, choose the folder with your backups.</p>}
    </ConfirmDialog>
  );
}

interface RestoreProblem {
  name: string;
  text: string;
}

/** Sums up how a restore went. */
function describeRestore(
  choices: RestoreChoice[],
  problems: RestoreProblem[],
  undoing: boolean,
): Notice {
  const [first] = choices;
  if (choices.length === 1) {
    if (problems.length > 0) return { error: true, text: problems[0].text };
    if (undoing) return { text: `Undone. The save of ${first.name} is back to how it was.` };
    const from = first.when ? ` from ${formatDate(first.when)}` : "";
    return { text: `Restored the save of ${first.name}${from}.` };
  }
  const count = countGames(choices.length - problems.length);
  const text = undoing ? `Put back the earlier saves of ${count}.` : `Restored ${count}.`;
  if (problems.length === 0) return { text };
  return {
    error: true,
    text: `${text} ${countGames(problems.length)} had a problem:`,
    lines: problems.map((problem) => `${problem.name}: ${problem.text}`),
  };
}

/** A ring with eight teeth. The teeth are the dashes of a dashed circle. */
function Gear() {
  return (
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" aria-hidden>
      <circle cx="12" cy="12" r="5.5" strokeWidth="3" />
      <circle cx="12" cy="12" r="8.6" strokeWidth="3.4" pathLength="80" strokeDasharray="5 5" />
    </svg>
  );
}

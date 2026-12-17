import { useCallback, useEffect, useRef, useState } from "react";
import { About } from "./About";
import { AddGame } from "./AddGame";
import * as api from "./api";
import type { FolderContents, FoundBackup, Game, Library } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { FilterPanel } from "./FilterPanel";
import {
  countFilters,
  filterAndSort,
  hasSaves,
  NO_FILTERS,
  SORT_LABELS,
  type Filters,
  type Sort,
} from "./filters";
import { countGames, formatBytes, formatDate } from "./format";
import { GameCard, GameRow } from "./GameCard";
import { GameDetails } from "./GameDetails";
import { ProgressBar, toPercent, type Progress } from "./ProgressBar";
import { RestoreDialog } from "./RestoreDialog";
import { SettingsDialog } from "./SettingsDialog";
import { usePosters } from "./usePosters";
import { useSaved } from "./useSaved";
import "./App.css";

const NO_GAMES: Game[] = [];
const SORTS = Object.keys(SORT_LABELS) as Sort[];

interface Notice {
  text: string;
  /** More about it, one line each. */
  lines?: string[];
  error?: boolean;
  action?: { label: string; run: () => void };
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
  /** Shows the green bar during a backup or a restore. */
  const [progress, setProgress] = useState<Progress | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [search, setSearch] = useState("");
  const [showFilters, setShowFilters] = useState(false);
  // Filters start empty at every launch, so no game seems to have disappeared.
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const [sort, setSort] = useSaved("sort", SORTS, "name");
  const [view, setView] = useSaved("view", ["grid", "list"], "grid");
  const [openGame, setOpenGame] = useState<string | null>(null);
  /** The name to start with while adding a folder, or null when not adding. */
  const [addingTo, setAddingTo] = useState<string | null>(null);
  /** The number of backups each game keeps, while asking whether to back up every game. */
  const [askingBackUpAll, setAskingBackUpAll] = useState<{ keepBackups: number } | null>(null);
  /** What was found in a folder to restore from, until the user confirms or cancels. */
  const [found, setFound] = useState<{ contents: FolderContents; onlyGame?: string } | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [showAbout, setShowAbout] = useState(false);

  const games = library?.games ?? NO_GAMES;
  const listView = view === "list";
  // The list is text only, so it doesn't look for posters either.
  const { posters, reload: reloadPoster, retryMissing } = usePosters(listView ? NO_GAMES : games);

  const refresh = useCallback(async () => {
    const next = await api.getLibrary();
    setLibrary(next);
    return next;
  }, []);

  const scan = useCallback(async () => {
    setScanning(true);
    try {
      await api.scanLibrary();
      await refresh();
    } catch (reason) {
      setNotice({
        error: true,
        text: `The scan didn't finish. ${reason} If this is the first scan, check your internet connection.`,
      });
    } finally {
      setScanning(false);
    }
  }, [refresh]);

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

  async function chooseBackupFolder(): Promise<boolean> {
    const folder = await api.pickFolder("Choose where to keep your backups");
    if (!folder) return false;
    let saved = false;
    await perform("Opening the backup folder…", async () => {
      await api.setBackupFolder(folder);
      saved = true;
      return { text: `Backups will be kept in ${folder}.` };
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
    await perform(name ? "Backing up…" : "Checking which saves changed…", async () => {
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
        if (report.backedUp.length > 0) return { text: "Backed up." };
        return report.unchanged.length > 0
          ? { text: "Nothing changed since the last backup, so there was nothing to do." }
          : { error: true, text: "No saves were found to back up." };
      }
      const unchanged = report.unchanged.length;
      const skipped = report.skipped.length;
      return {
        text:
          `Backed up ${countGames(report.backedUp.length)}.` +
          (unchanged > 0 ? ` ${countGames(unchanged)} had no changes.` : "") +
          (skipped > 0 ? ` Skipped ${countGames(skipped)} with cloud saves.` : ""),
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

  async function folderAdded(name: string) {
    setAddingTo(null);
    setOpenGame(name);
    await perform("Looking for saves…", async () => {
      const game = (await refresh()).games.find((game) => game.name === name);
      return game && hasSaves(game)
        ? { text: `Folder added. ${name}: ${formatBytes(game.saveBytes)}.` }
        : { text: "Folder added, but it's empty right now." };
    });
  }

  const removeFolder = (name: string, path: string) =>
    perform("Removing the folder…", async () => {
      await api.removeAddedPath(name, path);
      return { text: "Folder removed. Its saves and backups are still there." };
    });

  const setProgram = (name: string, program: string | null) =>
    perform("Saving…", async () => {
      await api.setProgram(name, program);
      return {
        text: program
          ? `SaveShip will back up ${name} after that program closes.`
          : "SaveShip will look for the game by its folder name again.",
      };
    });

  async function chooseProgram(name: string) {
    const program = await api.pickProgram();
    if (program) await setProgram(name, program);
  }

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
  const activeFilters = backupsKnown ? filters : { ...filters, status: NO_FILTERS.status };
  const filterCount = countFilters(activeFilters);
  const visible = filterAndSort(games, search, activeFilters, sort);
  const totalBytes = games.reduce((sum, game) => sum + game.saveBytes, 0);
  const selected = games.find((game) => game.name === openGame);

  const busyText =
    busy && typeof progress === "number" ? `${busy} ${toPercent(progress)}%` : busy;

  const noticeBox = notice && (
    <div className={notice.error ? "notice error" : "notice"} role={notice.error ? "alert" : "status"}>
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
          {busyText ??
            (scanning
              ? "Scanning for saves…"
              : library &&
                (visible.length < games.length ? `${visible.length} of ` : "") +
                  `${countGames(games.length)}, ${formatBytes(totalBytes)}`)}
        </p>
        <input
          type="search"
          placeholder="Search games"
          aria-label="Search games"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
        <button aria-expanded={showFilters} onClick={() => setShowFilters(!showFilters)}>
          Filter and sort{filterCount > 0 && ` (${filterCount})`}
        </button>
        <button
          className="primary"
          onClick={() => void askBackUpAll()}
          disabled={busy !== null || games.length === 0}
        >
          Back up
        </button>
        <button onClick={() => void chooseRestoreFolder()} disabled={busy !== null || !library}>
          Restore
        </button>
        <button onClick={() => setAddingTo("")} disabled={busy !== null}>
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
      </header>

      <main>
        {showFilters && (
          <FilterPanel
            filters={activeFilters}
            sort={sort}
            listView={listView}
            backupsKnown={backupsKnown}
            onFilters={setFilters}
            onSort={setSort}
            onListView={(on) => setView(on ? "list" : "grid")}
          />
        )}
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
        {!selected && noticeBox}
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
            <h2>No games match</h2>
            <button
              onClick={() => {
                setSearch("");
                setFilters(NO_FILTERS);
              }}
            >
              Show every game
            </button>
          </div>
        )}

        <ul className={listView ? "list" : "grid"}>
          {visible.map((game) => {
            const shared = { game, backupsKnown, onOpen: () => openDetails(game.name) };
            return listView ? (
              <GameRow key={game.name} {...shared} />
            ) : (
              <GameCard key={game.name} {...shared} poster={posters[game.name]} />
            );
          })}
        </ul>
      </main>

      {selected && (
        <GameDetails
          key={selected.name}
          game={selected}
          poster={posters[selected.name]}
          showPoster={!listView}
          busy={busyText}
          notice={noticeBox}
          onBackUp={() => void backUp(selected.name)}
          onRestore={({ id, when }) => void restore([{ name: selected.name, id, when }])}
          onRestoreFromFolder={() => void chooseRestoreFolder(selected.name)}
          onAddFolder={() => setAddingTo(selected.name)}
          onRemoveFolder={(path) => void removeFolder(selected.name, path)}
          onChooseProgram={() => void chooseProgram(selected.name)}
          onForgetProgram={() => void setProgram(selected.name, null)}
          onChoosePoster={() => void choosePoster(selected)}
          onRemovePoster={() => void setPoster(selected, null)}
          onClose={() => setOpenGame(null)}
        />
      )}
      {addingTo !== null && (
        <AddGame
          initialName={addingTo}
          knownNames={games.map((game) => game.name)}
          onAdded={(name) => void folderAdded(name)}
          onClose={() => setAddingTo(null)}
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
        </ConfirmDialog>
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
          onKeyChanged={retryMissing}
          onCloudChanged={() => void refresh().catch(() => undefined)}
          onShowAbout={() => setShowAbout(true)}
          onClose={() => setShowSettings(false)}
        />
      )}
      {showAbout && <About onClose={() => setShowAbout(false)} />}
      {progress !== null && <ProgressBar progress={progress} label={busy ?? "Working…"} />}
    </>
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
    return { text: first.when ? `Restored the save from ${formatDate(first.when)}.` : "Restored." };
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

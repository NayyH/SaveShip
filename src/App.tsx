import { useCallback, useEffect, useRef, useState } from "react";
import { About } from "./About";
import { AddGame } from "./AddGame";
import * as api from "./api";
import type { Game, Library } from "./api";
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
import { SettingsDialog } from "./SettingsDialog";
import { usePosters } from "./usePosters";
import { useSaved } from "./useSaved";
import "./App.css";

const NO_GAMES: Game[] = [];
const SORTS = Object.keys(SORT_LABELS) as Sort[];

interface Notice {
  text: string;
  error?: boolean;
  action?: { label: string; run: () => void };
}

export default function App() {
  const [library, setLibrary] = useState<Library | null>(null);
  const [scanning, setScanning] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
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

  async function backUp(name?: string) {
    if (!library?.backupFolder && !(await chooseBackupFolder())) return;
    await perform(name ? "Backing up…" : "Backing up every game…", async () => {
      const report = await api.backUp(name);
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

  async function restore(name: string, id: string, undoing = false) {
    const backup = games.find((game) => game.name === name)?.backups.find((b) => b.id === id);
    await perform("Backing up your current save, then restoring…", async () => {
      const { undoId, complete } = await api.restoreBackup(name, id);
      const action = undoId
        ? { label: undoing ? "Redo" : "Undo", run: () => void restore(name, undoId, !undoing) }
        : undefined;
      if (!complete) {
        return {
          error: true,
          text: "Some files couldn't be restored. Close the game, then try again or undo.",
          action,
        };
      }
      if (undoing) return { text: "Undone. Your save is back to how it was.", action };
      return {
        text: backup ? `Restored the save from ${formatDate(backup.when)}.` : "Restored.",
        action,
      };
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

  const noticeBox = notice && (
    <div className={notice.error ? "notice error" : "notice"} role={notice.error ? "alert" : "status"}>
      <span className="selectable">{notice.text}</span>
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
          {busy ??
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
          onClick={() => void backUp()}
          disabled={busy !== null || games.length === 0}
        >
          Back up all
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
          busy={busy}
          notice={noticeBox}
          onBackUp={() => void backUp(selected.name)}
          onRestore={(id) => void restore(selected.name, id)}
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
    </>
  );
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

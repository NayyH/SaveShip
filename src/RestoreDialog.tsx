import { useState } from "react";
import type { FolderContents, FoundBackup, Game } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { Dialog } from "./Dialog";
import { hasSaves } from "./filters";
import { countGames, formatBytes, formatDate } from "./format";

interface Props {
  contents: FolderContents;
  /** Set when restoring a single game. Then the list has every version of it. */
  onlyGame?: string;
  /** The games in the library, to compare with. */
  games: Game[];
  onRestore: (backups: FoundBackup[]) => void;
  onClose: () => void;
}

/** Shows what a folder has to offer. Nothing is restored until the user confirms. */
export function RestoreDialog({ contents, onlyGame, games, onRestore, onClose }: Props) {
  const inLibrary = (backup: FoundBackup) => games.find((game) => game.name === backup.game);
  const isMissing = (backup: FoundBackup) => !hasSavesHere(inLibrary(backup));
  const usable = contents.backups.filter(canRestore);
  const [chosen, setChosen] = useState<FoundBackup[]>(
    // Games that already have a save have to be picked on purpose.
    onlyGame
      ? usable.slice(0, 1)
      : usable.filter((backup) => backup.effect === "adds" && isMissing(backup)),
  );
  const [warning, setWarning] = useState(false);
  const replaced = chosen.filter((backup) => backup.effect === "replaces");
  // Those that can't be restored go to the end.
  const rows = [...usable, ...contents.backups.filter((backup) => !canRestore(backup))];
  const allChosen = chosen.length === usable.length;

  function toggle(backup: FoundBackup) {
    if (onlyGame) setChosen([backup]);
    else if (chosen.includes(backup)) setChosen(chosen.filter((other) => other !== backup));
    else setChosen([...chosen, backup]);
  }

  const title = onlyGame ? `Restore ${onlyGame}` : "Restore saves";
  if (warning) {
    return (
      <ConfirmDialog
        title={
          replaced.length > 0
            ? `Overwrite the current saves of ${countGames(replaced.length)}?`
            : `Restore ${countGames(chosen.length)}?`
        }
        onCancel={() => setWarning(false)}
        onContinue={() => onRestore(chosen)}
      >
        {replaced.length === 0 ? (
          <p>This doesn't overwrite any current save.</p>
        ) : (
          <>
            <p>
              The current saves in these folders will be overwritten. Each one is backed up first, so
              you can undo this.
            </p>
            <ul className="rows">
              {replaced.map((backup) => (
                <li key={backup.game}>
                  <span className="grow">
                    <strong>{backup.game}</strong>
                    {backup.folders.map((folder) => (
                      <small key={folder}>{folder}</small>
                    ))}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
      </ConfirmDialog>
    );
  }
  return (
    <Dialog className="restore" label={title} onClose={onClose}>
      <h2>{title}</h2>
      <p className="muted selectable">From {contents.folder}</p>
      {usable.length === 0 ? (
        <p>There is nothing to restore here.</p>
      ) : (
        <p>
          Close {onlyGame ? "the game" : "these games"} first. A current save is always backed up
          before it's replaced, so you can undo this.
          {!onlyGame &&
            " These are the newest backups. For an older one, open the game and press Restore there."}
        </p>
      )}

      {!onlyGame && usable.length > 1 && (
        <button className="select-all" onClick={() => setChosen(allChosen ? [] : usable)}>
          {allChosen ? "Select none" : "Select all"}
        </button>
      )}
      <ul className="rows">
        {rows.map((backup) => (
          <li key={`${backup.game}/${backup.id}`}>
            <label>
              <input
                type={onlyGame ? "radio" : "checkbox"}
                name="backup"
                disabled={!canRestore(backup)}
                checked={chosen.includes(backup)}
                onChange={() => toggle(backup)}
              />
              <span className="grow">
                <strong>{onlyGame ? formatDate(backup.when) : backup.game}</strong>
                <span className="muted">
                  {!onlyGame && ` · ${formatDate(backup.when)}`} · {formatBytes(backup.bytes)}
                </span>
                <span className={statusClass(backup)}>{describe(backup, inLibrary(backup))}</span>
                {backup.folders.map((folder) => (
                  <small key={folder}>{folder}</small>
                ))}
              </span>
            </label>
          </li>
        ))}
      </ul>

      <div className="dialog-end">
        <button onClick={onClose}>{usable.length === 0 ? "Close" : "Cancel"}</button>
        {usable.length > 0 && (
          <button
            className="primary"
            disabled={chosen.length === 0}
            onClick={() => (onlyGame ? onRestore(chosen) : setWarning(true))}
          >
            {onlyGame
              ? "Restore this backup"
              : `Restore${chosen.length > 0 ? ` ${countGames(chosen.length)}` : ""}`}
          </button>
        )}
      </div>
    </Dialog>
  );
}

function canRestore(backup: FoundBackup): boolean {
  return backup.problem === null && backup.effect !== "nothing";
}

function statusClass(backup: FoundBackup): string {
  if (backup.problem) return "status problem";
  return backup.effect === "replaces" ? "status replaces" : "status muted";
}

/** What restoring this backup would do. */
function describe(backup: FoundBackup, game?: Game): string {
  if (backup.problem) return backup.problem;
  if (backup.effect === "nothing") return "The same as your current save";
  if (backup.effect === "replaces") return "Replaces your current save";
  if (!hasSavesHere(game)) return "No save on this PC yet";
  return backup.folders.some((folder) => game.saveFolders.some((own) => overlap(folder, own)))
    ? "Only adds files your current save doesn't have"
    : "Goes to a different folder than your current save, so the game may not see it";
}

// `game is Game` tells TypeScript that the game can't be undefined when this is true.
function hasSavesHere(game?: Game): game is Game {
  return game !== undefined && hasSaves(game);
}

/** True if the folders are the same, or one is inside the other. */
function overlap(a: string, b: string): boolean {
  const [one, two] = [`${a}\\`.toLowerCase(), `${b}\\`.toLowerCase()];
  return one.startsWith(two) || two.startsWith(one);
}

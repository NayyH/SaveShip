import { useEffect, useState, type ReactNode } from "react";
import { getSaveLocations, type Backup, type Game } from "./api";
import { Dialog } from "./Dialog";
import { hasSaves, isLeftOut } from "./filters";
import { formatBytes, formatDate } from "./format";
import { Poster } from "./GameCard";

interface Props {
  game: Game;
  poster?: string;
  /** False in the text-only list. */
  showPoster: boolean;
  /** What is happening right now, such as "Backing up…", or null. */
  busy: string | null;
  /** The result of the last action, shown inside the dialog. */
  notice: ReactNode;
  onBackUp: () => void;
  onRestore: (backup: Backup) => void;
  onRestoreFromFolder: () => void;
  onEditLocations: () => void;
  onToggleExcluded: () => void;
  onChooseProgram: () => void;
  onForgetProgram: () => void;
  onChoosePoster: () => void;
  onRemovePoster: () => void;
  onClose: () => void;
}

export function GameDetails(props: Props) {
  const { game, poster, busy, notice } = props;
  // Rust names your own images "own-…", so the address tells them apart.
  const isOwnPoster = poster !== undefined && /own-[^\\/%]*$/.test(poster);
  const program = game.program ?? game.foundProgram;
  /** Places where SaveShip also looks, but that have no saves in them. */
  const [emptyLocations, setEmptyLocations] = useState<string[]>([]);

  // `game` is a new object each time the library is updated, so this stays up to date.
  useEffect(() => {
    let current = true;
    getSaveLocations(game.name).then(
      ({ locations }) => {
        const empty = locations.filter((location) => !location.found);
        if (current) setEmptyLocations(empty.map((location) => location.text));
      },
      // They are only extra information here.
      (reason) => console.error("Reading the save locations failed:", reason),
    );
    return () => {
      current = false;
    };
  }, [game]);

  return (
    <Dialog className="details" label={game.name} onClose={props.onClose}>
      <div className={props.showPoster ? "layout" : undefined}>
        {props.showPoster && (
          <div className="poster-side">
            <Poster name={game.name} url={poster} />
            <button disabled={busy !== null} onClick={props.onChoosePoster}>
              Change poster
            </button>
            {isOwnPoster && (
              <button disabled={busy !== null} onClick={props.onRemovePoster}>
                Remove my image
              </button>
            )}
          </div>
        )}
        <div>
          <h2>{game.name}</h2>
          <p className="muted">
            {hasSaves(game) ? formatBytes(game.saveBytes) : "No saves found on this PC"}
          </p>
          <div className="actions">
            <button className="primary" onClick={props.onBackUp} disabled={busy !== null}>
              Back up now
            </button>
            <button
              title="Restore from a folder you choose"
              onClick={props.onRestoreFromFolder}
              disabled={busy !== null}
            >
              Restore
            </button>
          </div>
          {busy ? (
            <p className="muted" role="status">
              {busy}
            </p>
          ) : (
            notice
          )}

          <label className="check">
            <input
              type="checkbox"
              checked={game.excluded}
              disabled={busy !== null}
              onChange={props.onToggleExcluded}
            />
            Exclude this game
          </label>
          {isLeftOut(game) && (
            <p className="muted">
              {game.excluded
                ? "SaveShip doesn't back it up by itself."
                : "SaveShip already doesn't back it up by itself, because the platform it was installed with keeps its saves in the cloud. You can change that in Settings."}
              {" “Back up now” still works."}
            </p>
          )}

          <h3>Save locations</h3>
          {game.saveFolders.length + emptyLocations.length > 0 && (
            <ul className="rows">
              {game.saveFolders.map((folder) => (
                <li key={folder}>
                  <span className="grow selectable">{folder}</span>
                </li>
              ))}
              {emptyLocations.map((location) => (
                <li key={location} className="muted">
                  <span className="grow selectable">{location}</span>
                  Nothing found
                </li>
              ))}
            </ul>
          )}
          <div className="actions">
            <button disabled={busy !== null} onClick={props.onEditLocations}>
              Edit locations
            </button>
          </div>

          <h3>Backups</h3>
          {game.backups.length === 0 ? (
            <p className="muted">None yet.</p>
          ) : (
            <ul className="rows">
              {game.backups.map((backup) => (
                <li key={backup.id}>
                  <span className="grow">
                    {formatDate(backup.when)}
                    {backup.comment && <span className="muted"> · {backup.comment}</span>}
                  </span>
                  <span className="muted">{formatBytes(backup.bytes)}</span>
                  <button disabled={busy !== null} onClick={() => props.onRestore(backup)}>
                    Restore
                  </button>
                </li>
              ))}
            </ul>
          )}

          <h3>Automatic backup</h3>
          {isLeftOut(game) ? (
            <p className="muted">Off, because this game is excluded.</p>
          ) : program ? (
            <ul className="rows">
              <li>
                <span className="grow selectable">
                  After {program} closes
                  <span className="muted"> · {game.program ? "Chosen by you" : "Found by SaveShip"}</span>
                </span>
                <div className="actions">
                  <button disabled={busy !== null} onClick={props.onChooseProgram}>
                    Change
                  </button>
                  {game.program && (
                    <button disabled={busy !== null} onClick={props.onForgetProgram}>
                      Remove
                    </button>
                  )}
                </div>
              </li>
            </ul>
          ) : (
            <>
              <p className="muted">
                SaveShip couldn't find this game's program, so it may not be installed. If it is,
                choose the program here to back it up after you play.
              </p>
              <div className="actions">
                <button disabled={busy !== null} onClick={props.onChooseProgram}>
                  Choose program
                </button>
              </div>
            </>
          )}
        </div>
      </div>
      <form method="dialog" className="dialog-end">
        <button>Close</button>
      </form>
    </Dialog>
  );
}

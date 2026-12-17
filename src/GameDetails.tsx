import { useState, type ReactNode } from "react";
import type { Backup, Game } from "./api";
import { Dialog } from "./Dialog";
import { hasSaves } from "./filters";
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
  onAddFolder: () => void;
  onRemoveFolder: (path: string) => void;
  onChooseProgram: () => void;
  onForgetProgram: () => void;
  onChoosePoster: () => void;
  onRemovePoster: () => void;
  onClose: () => void;
}

export function GameDetails(props: Props) {
  const { game, poster, busy, notice } = props;
  const [confirming, setConfirming] = useState<string | null>(null);
  // Rust names your own images "own-…", so the address tells them apart.
  const isOwnPoster = poster !== undefined && /own-[^\\/%]*$/.test(poster);
  // Folders you added are listed separately, because those can be removed.
  const foundFolders = game.saveFolders.filter(
    (folder) => !game.addedPaths.some((added) => isInside(folder, added)),
  );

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
          {game.skipped && (
            <p className="muted">
              Left out of automatic backups and the main “Back up” button, because it has cloud saves.
            </p>
          )}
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
            {!hasSaves(game) && (
              <button onClick={props.onAddFolder} disabled={busy !== null}>
                Add a save folder
              </button>
            )}
          </div>
          {busy ? (
            <p className="muted" role="status">
              {busy}
            </p>
          ) : (
            notice
          )}

          {foundFolders.length > 0 && (
            <>
              <h3>{foundFolders.length === 1 ? "Save folder" : "Save folders"}</h3>
              <ul className="rows">
                {foundFolders.map((folder) => (
                  <li key={folder}>
                    <span className="grow selectable">{folder}</span>
                  </li>
                ))}
              </ul>
            </>
          )}

          {game.addedPaths.length > 0 && (
            <>
              <h3>Folders you added</h3>
              <ul className="rows">
                {game.addedPaths.map((path) => (
                  <li key={path}>
                    <span className="grow selectable">{path}</span>
                    <button disabled={busy !== null} onClick={() => props.onRemoveFolder(path)}>
                      Remove
                    </button>
                  </li>
                ))}
              </ul>
              <p className="muted">Removing a folder keeps its saves and its backups.</p>
            </>
          )}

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
                  {confirming === backup.id ? (
                    <div className="confirm">
                      <p>
                        Close the game first. Your current save is backed up before it's replaced,
                        so you can undo this.
                      </p>
                      <div className="actions">
                        <button
                          className="primary"
                          disabled={busy !== null}
                          onClick={() => {
                            setConfirming(null);
                            props.onRestore(backup);
                          }}
                        >
                          Restore this backup
                        </button>
                        <button onClick={() => setConfirming(null)}>Cancel</button>
                      </div>
                    </div>
                  ) : (
                    <button disabled={busy !== null} onClick={() => setConfirming(backup.id)}>
                      Restore
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}

          <h3>Automatic backup</h3>
          {game.program ? (
            <ul className="rows">
              <li>
                <span className="grow selectable">After {game.program} closes</span>
                <button disabled={busy !== null} onClick={props.onForgetProgram}>
                  Remove
                </button>
              </li>
            </ul>
          ) : (
            <>
              <p className="muted">
                SaveShip recognizes most games by the folder they're installed in. If this one
                isn't backed up after you play, choose the program that stays open while you play.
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

/** True if `path` is `folder` itself or something in it. */
function isInside(path: string, folder: string): boolean {
  const [inner, outer] = [path.toLowerCase(), folder.toLowerCase()];
  return inner === outer || inner.startsWith(`${outer}\\`);
}

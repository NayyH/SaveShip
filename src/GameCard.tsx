import { useState, type MouseEvent } from "react";
import type { Game } from "./api";
import { isLeftOut, sizeOf } from "./filters";
import { formatBackupStatus, formatBytes } from "./format";
import type { GameActions } from "./GameMenu";

/** Picks a steady color from the name, so a game's card always looks the same. */
function hueFor(name: string): number {
  let hash = 0;
  for (const char of name) hash = (hash * 31 + char.charCodeAt(0)) % 360;
  return hash;
}

export function Poster({ name, url }: { name: string; url?: string }) {
  const [brokenUrl, setBrokenUrl] = useState<string>();

  return url && url !== brokenUrl ? (
    <img className="poster" src={url} alt="" loading="lazy" onError={() => setBrokenUrl(url)} />
  ) : (
    <div
      className="poster name-card"
      style={{ backgroundColor: `hsl(${hueFor(name)} 32% 27%)` }}
      aria-hidden="true"
    >
      {name}
    </div>
  );
}

interface Props {
  game: Game;
  /** False when the backup folder can't be read, so nothing is known about backups. */
  backupsKnown: boolean;
  onOpen: () => void;
  onContextMenu: (event: MouseEvent) => void;
}

/** Only games that still need a backup get the color that stands out. */
const statusClass = (game: Game, backupsKnown: boolean) =>
  backupsKnown && game.backups.length === 0 && !isLeftOut(game) ? "status not-backed-up" : "status";

export function GameCard(props: Props & { poster?: string }) {
  const { game, poster, backupsKnown, onOpen, onContextMenu } = props;
  return (
    <li className={isLeftOut(game) ? "card left-out" : "card"} onContextMenu={onContextMenu}>
      <button onClick={onOpen}>
        <Poster name={game.name} url={poster} />
        <h2 title={game.name}>{game.name}</h2>
        <p className={statusClass(game, backupsKnown)}>{formatBackupStatus(game, backupsKnown)}</p>
        <p>{formatBytes(sizeOf(game))}</p>
      </button>
    </li>
  );
}

/** The same game as one line of text, for the list. */
export function GameRow(props: Props & { busy: boolean; actions: GameActions }) {
  const { game, backupsKnown, busy, actions, onOpen, onContextMenu } = props;
  return (
    <li className={isLeftOut(game) ? "left-out" : undefined} onContextMenu={onContextMenu}>
      {/* The CSS stretches this button over the whole line, behind the other buttons. */}
      <button className="name" onClick={onOpen}>
        {game.name}
      </button>
      <div className="actions" role="group" aria-label={game.name}>
        <button disabled={busy} onClick={actions.onBackUp}>
          Back up
        </button>
        <button disabled={busy} onClick={actions.onRestore}>
          Restore
        </button>
        <button
          disabled={busy}
          title={game.excluded ? "Include In Backups" : "Exclude From Backups"}
          onClick={actions.onToggleExcluded}
        >
          {game.excluded ? "Include" : "Exclude"}
        </button>
      </div>
      <span className={statusClass(game, backupsKnown)}>
        {formatBackupStatus(game, backupsKnown, true)}
      </span>
      <span className="size">{formatBytes(sizeOf(game))}</span>
    </li>
  );
}

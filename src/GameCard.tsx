import { useState } from "react";
import type { Game } from "./api";
import { sizeOf } from "./filters";
import { formatBackupStatus, formatBytes } from "./format";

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
}

/** Only games that still need a backup get the color that stands out. */
const statusClass = (game: Game, backupsKnown: boolean) =>
  backupsKnown && game.backups.length === 0 && !game.skipped ? "status not-backed-up" : "status";

export function GameCard({ game, poster, backupsKnown, onOpen }: Props & { poster?: string }) {
  return (
    <li className="card">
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
export function GameRow({ game, backupsKnown, onOpen }: Props) {
  return (
    <li>
      <button onClick={onOpen}>
        <span className="name">{game.name}</span>
        <span className={statusClass(game, backupsKnown)}>
          {formatBackupStatus(game, backupsKnown, true)}
        </span>
        <span className="size">{formatBytes(sizeOf(game))}</span>
      </button>
    </li>
  );
}

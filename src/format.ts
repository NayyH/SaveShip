import type { Game } from "./api";
import { isLeftOut } from "./filters";

export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(unit === 0 || value >= 100 ? 0 : 1)} ${units[unit]}`;
}

/** Says when a game was last backed up. `detailed` adds what happened since. */
export function formatBackupStatus(game: Game, backupsKnown: boolean, detailed = false): string {
  if (!backupsKnown) return "Backup status unknown";
  const latest = game.backups[0];
  if (isLeftOut(game)) {
    const reason = game.excluded ? "Excluded" : "Excluded, has cloud saves";
    return latest && detailed ? `${reason}, last backup ${formatAgo(latest.when)}` : reason;
  }
  if (!latest) return "Not backed up yet";
  const when = `Backed up ${formatAgo(latest.when)}`;
  if (!detailed) return when;
  return game.changed ? `${when}, changed since` : when;
}

const dateTime = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

export function formatDate(when: string | Date): string {
  return dateTime.format(new Date(when));
}

/** For example "just now", "3 hours ago" or "yesterday". */
export function formatAgo(when: string): string {
  const minutes = Math.round((Date.now() - new Date(when).getTime()) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return relative.format(-minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (hours < 24) return relative.format(-hours, "hour");
  const days = Math.round(hours / 24);
  if (days < 30) return relative.format(-days, "day");
  if (days < 365) return relative.format(-Math.round(days / 30), "month");
  return relative.format(-Math.round(days / 365), "year");
}

export function countGames(count: number): string {
  return `${count} ${count === 1 ? "game" : "games"}`;
}

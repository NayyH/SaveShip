import type { Game } from "./api";

// Ludusavi sorts by name, size and status, and filters by status, by source and by shared
// files. Its other filters are about turning off single games and files, which SaveShip
// doesn't do.

export interface Filters {
  status: Status;
  source: Source;
  files: Files;
}

export type Status = "any" | "new" | "changed" | "same" | "gone" | "skipped";
export type Source = "any" | "found" | "added";
export type Files = "any" | "shared" | "unique";
export type Sort = "name" | "nameReversed" | "largest" | "smallest" | "newest" | "oldest" | "status";

export const NO_FILTERS: Filters = { status: "any", source: "any", files: "any" };

// The order here is the order in the menus.

export const STATUS_LABELS: Record<Status, string> = {
  any: "Any",
  new: "Not backed up",
  changed: "Changed since backup",
  same: "Up to date",
  gone: "Only in backups",
  skipped: "Skipped, has cloud saves",
};

export const SOURCE_LABELS: Record<Source, string> = {
  any: "Any",
  found: "Found automatically",
  added: "Added by hand",
};

export const FILES_LABELS: Record<Files, string> = {
  any: "Any",
  shared: "Shared with another game",
  unique: "Not shared",
};

export const SORT_LABELS: Record<Sort, string> = {
  name: "Name, A to Z",
  nameReversed: "Name, Z to A",
  largest: "Largest first",
  smallest: "Smallest first",
  newest: "Newest backup first",
  oldest: "Oldest backup first",
  status: "Needs a backup first",
};

/** Some saves are only in the registry, so their size is 0. */
export const hasSaves = (game: Game) => game.saveBytes > 0 || game.saveFolders.length > 0;

/** The size of the saves, or of the newest backup when the saves are gone. */
export const sizeOf = (game: Game) =>
  hasSaves(game) ? game.saveBytes : (game.backups[0]?.bytes ?? 0);

const STATUS_CHECKS: Record<Status, (game: Game) => boolean> = {
  any: () => true,
  new: (game) => game.backups.length === 0,
  changed: (game) => game.backups.length > 0 && game.changed,
  same: (game) => game.backups.length > 0 && !game.changed && hasSaves(game),
  gone: (game) => game.backups.length > 0 && !hasSaves(game),
  skipped: (game) => game.skipped,
};

const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, undefined, { numeric: true });

/** When the newest backup was made. Games without one count as the very oldest. */
const lastBackup = (game: Game) =>
  game.backups.length > 0 ? new Date(game.backups[0].when).getTime() : 0;

function urgency(game: Game): number {
  const mostUrgentFirst: Status[] = ["skipped", "new", "changed", "same", "gone"];
  const status = mostUrgentFirst.findIndex((status) => STATUS_CHECKS[status](game));
  return status === 0 ? mostUrgentFirst.length : status; // Skipped games can wait.
}

const COMPARE: Record<Sort, (a: Game, b: Game) => number> = {
  name: byName,
  nameReversed: (a, b) => byName(b, a),
  largest: (a, b) => sizeOf(b) - sizeOf(a),
  smallest: (a, b) => sizeOf(a) - sizeOf(b),
  newest: (a, b) => lastBackup(b) - lastBackup(a),
  oldest: (a, b) => lastBackup(a) - lastBackup(b),
  status: (a, b) => urgency(a) - urgency(b),
};

export function filterAndSort(games: Game[], search: string, filters: Filters, sort: Sort) {
  const query = search.trim().toLowerCase();
  return games
    .filter(
      (game) =>
        game.name.toLowerCase().includes(query) &&
        STATUS_CHECKS[filters.status](game) &&
        (filters.source === "any" || (filters.source === "added") === game.addedPaths.length > 0) &&
        (filters.files === "any" || (filters.files === "shared") === game.sharesFiles),
    )
    .sort((a, b) => COMPARE[sort](a, b) || byName(a, b));
}

export const countFilters = (filters: Filters) =>
  Object.values(filters).filter((choice) => choice !== "any").length;

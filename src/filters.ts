import type { Game } from "./api";

export type Sort = "recent" | "size" | "name";

/** The order here is the order in the menu. */
export const SORT_LABELS: Record<Sort, string> = {
  recent: "Recent",
  size: "Size",
  name: "Name",
};

/** True if a game is only backed up with "Back up now" on its own page. */
export function isLeftOut(game: Game): boolean {
  return game.excluded || game.skipped;
}

/** Some saves are only in the registry, so their size is 0. */
export const hasSaves = (game: Game) => game.saveBytes > 0 || game.saveFolders.length > 0;

/** The size of the saves, or of the newest backup when the saves are gone. */
export const sizeOf = (game: Game) =>
  hasSaves(game) ? game.saveBytes : (game.backups[0]?.bytes ?? 0);

const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, undefined, { numeric: true });

/** When the newest backup was made. Games without one come last. */
const lastBackup = (game: Game) =>
  game.backups.length > 0 ? new Date(game.backups[0].when).getTime() : 0;

const COMPARE: Record<Sort, (a: Game, b: Game) => number> = {
  recent: (a, b) => lastBackup(b) - lastBackup(a),
  size: (a, b) => sizeOf(b) - sizeOf(a),
  name: byName,
};

export function searchAndSort(games: Game[], search: string, sort: Sort) {
  const query = search.trim().toLowerCase();
  return games
    .filter((game) => game.name.toLowerCase().includes(query))
    .sort((a, b) => COMPARE[sort](a, b) || byName(a, b));
}

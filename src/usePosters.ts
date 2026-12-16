import { useCallback, useEffect, useRef, useState } from "react";
import { getPoster, type Game } from "./api";

const DOWNLOADS_AT_ONCE = 6;

/** Loads posters a few at a time. `posters` holds image URLs keyed by game name. */
export function usePosters(games: Game[]) {
  const [posters, setPosters] = useState<Record<string, string>>({});
  // The library refreshes often, so remember which posters were already asked for.
  const asked = useRef(new Set<string>());

  const load = useCallback(async (game: Game) => {
    asked.current.add(game.name);
    try {
      const url = await getPoster(game.name, game.steamId);
      setPosters(({ [game.name]: _old, ...others }) =>
        url ? { ...others, [game.name]: url } : others,
      );
    } catch (error) {
      // Usually means offline. The name card stays, and the next refresh retries.
      console.warn(`No poster for ${game.name}:`, error);
      asked.current.delete(game.name);
    }
  }, []);

  const loadMissing = useCallback(
    (games: Game[]) => {
      const queue = games.filter((game) => !asked.current.has(game.name));
      queue.forEach((game) => asked.current.add(game.name));

      async function worker() {
        for (let game = queue.shift(); game; game = queue.shift()) await load(game);
      }
      for (let i = 0; i < DOWNLOADS_AT_ONCE; i++) void worker();
    },
    [load],
  );

  useEffect(() => loadMissing(games), [games, loadMissing]);

  /** Looks again for posters that weren't found, for example after adding an API key. */
  function retryMissing() {
    for (const game of games) if (!posters[game.name]) asked.current.delete(game.name);
    loadMissing(games);
  }

  return { posters, reload: load, retryMissing };
}

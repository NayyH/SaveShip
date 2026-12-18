import { useEffect, useLayoutEffect, useRef, type KeyboardEvent } from "react";
import type { Game } from "./api";

/** What can be done with a game without opening its page. */
export interface GameActions {
  onBackUp: () => void;
  onRestore: () => void;
  /** Excludes the game, or includes it again. */
  onToggleExcluded: () => void;
  /** Only for games added by hand. */
  onRemove?: () => void;
}

interface Props extends GameActions {
  game: Game;
  /** Where the mouse was. */
  x: number;
  y: number;
  busy: boolean;
  onClose: () => void;
}

/** The menu you get by right-clicking a game. */
export function GameMenu({ game, x, y, busy, onClose, ...actions }: Props) {
  const menu = useRef<HTMLDivElement>(null);

  // As a popover, the browser closes it with Escape or a click anywhere else.
  // This runs before the window is drawn, so the menu never shows in the wrong place.
  useLayoutEffect(() => {
    const element = menu.current;
    if (!element) return;
    element.showPopover();
    // Near an edge, move it so that it fits in the window.
    element.style.left = `${Math.max(0, Math.min(x, innerWidth - element.offsetWidth - 4))}px`;
    element.style.top = `${Math.max(0, Math.min(y, innerHeight - element.offsetHeight - 4))}px`;
    element.focus();
  }, [x, y]);

  // The game would move away from under the menu.
  useEffect(() => {
    const close = () => menu.current?.hidePopover();
    addEventListener("scroll", close);
    addEventListener("resize", close);
    return () => {
      removeEventListener("scroll", close);
      removeEventListener("resize", close);
    };
  }, []);

  function moveWithArrows(event: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const items = [...(menu.current?.querySelectorAll("button:enabled") ?? [])] as HTMLElement[];
    if (items.length === 0) return;
    const current = items.indexOf(document.activeElement as HTMLElement);
    const next = current < 0 && step < 0 ? items.length - 1 : current + step;
    items[(next + items.length) % items.length].focus();
  }

  /** `always` items can be used while a backup or a restore runs. */
  const item = (label: string, run: () => void, always = false) => (
    <button
      role="menuitem"
      disabled={busy && !always}
      onClick={() => {
        menu.current?.hidePopover();
        run();
      }}
    >
      {label}
    </button>
  );

  return (
    <div
      ref={menu}
      popover="auto"
      className="game-menu"
      role="menu"
      aria-label={game.name}
      tabIndex={-1}
      onKeyDown={moveWithArrows}
      onContextMenu={(event) => event.preventDefault()}
      onToggle={(event) => {
        if (event.newState === "closed") onClose();
      }}
    >
      {item("Back up", actions.onBackUp)}
      {item("Restore", actions.onRestore)}
      {item(
        game.excluded ? "Include In Backups" : "Exclude From Backups",
        actions.onToggleExcluded,
        true,
      )}
      {actions.onRemove && item("Remove Game", actions.onRemove)}
    </div>
  );
}

/**
 * Excluding and including games without waiting.
 *
 * A choice shows on the card at once and is saved in the background. Choices made while
 * one is being saved wait, and are then saved together. If saving fails, the cards go back
 * to what is really saved, and `onError` says which games.
 */

type Send = (changes: Record<string, boolean>) => Promise<void>;
type Done = (saved: boolean) => void;

export class ExclusionQueue {
  /** What the user chose last, for games whose choice the library may not show yet. */
  private wanted = new Map<string, boolean>();
  /** What is known to be saved, for those games. */
  private saved = new Map<string, boolean>();
  /** Chosen, but not sent yet. */
  private queued = new Map<string, boolean>();
  /** Being saved right now. */
  private sending: Map<string, boolean> | null = null;
  /** Who waits to hear whether a choice was saved, by game. */
  private waitingQueued = new Map<string, Done[]>();
  private waitingSent = new Map<string, Done[]>();

  private send: Send;
  private onChange: () => void;
  private onError: (games: string[], reason: unknown) => void;

  constructor(
    send: Send,
    onChange: () => void,
    onError: (games: string[], reason: unknown) => void,
  ) {
    this.send = send;
    this.onChange = onChange;
    this.onError = onError;
  }

  /**
   * Excludes a game, or includes it again. Resolves to true once this choice is saved, or
   * to false if saving failed or the user changed their mind before it was sent.
   */
  choose(game: string, excluded: boolean): Promise<boolean> {
    this.wanted.set(game, excluded);
    this.queued.set(game, excluded);
    // An earlier choice for this game that wasn't sent yet won't be.
    for (const done of this.waitingQueued.get(game) ?? []) done(false);
    const result = new Promise<boolean>((resolve) => this.waitingQueued.set(game, [resolve]));
    this.onChange();
    void this.sendNext();
    return result;
  }

  /** Whether a game shows as excluded, given what the library says. */
  isExcluded(game: string, inLibrary: boolean): boolean {
    return this.wanted.get(game) ?? inLibrary;
  }

  /** True while choices are waiting or being saved. */
  get pending(): boolean {
    return this.sending !== null || this.queued.size > 0;
  }

  /**
   * Called with each new library. Forgets choices the library shows by now. Others are kept,
   * because the library may have been read just before they were saved.
   */
  settle(library: { name: string; excluded: boolean }[]) {
    for (const { name, excluded } of library) {
      const busy = this.queued.has(name) || this.sending?.has(name);
      if (!busy && this.wanted.get(name) === excluded) {
        this.wanted.delete(name);
        this.saved.delete(name);
      }
    }
  }

  private async sendNext() {
    if (this.sending || this.queued.size === 0) return;
    const batch = this.queued;
    this.queued = new Map();
    this.sending = batch;
    this.waitingSent = this.waitingQueued;
    this.waitingQueued = new Map();

    let failure: { reason: unknown } | null = null;
    try {
      await this.send(Object.fromEntries(batch));
    } catch (reason) {
      failure = { reason };
    }

    this.sending = null;
    for (const [game, excluded] of batch) {
      if (!failure) this.saved.set(game, excluded);
      else if (!this.queued.has(game)) {
        // Show what is really saved again. A newer choice is still on its way.
        const saved = this.saved.get(game);
        if (saved === undefined) this.wanted.delete(game);
        else this.wanted.set(game, saved);
      }
      for (const done of this.waitingSent.get(game) ?? []) done(!failure);
    }
    this.waitingSent = new Map();
    if (failure) this.onError([...batch.keys()], failure.reason);
    this.onChange();
    void this.sendNext();
  }
}

// Whether the deck on screen is on disk yet. The engine saves half a second after the last change,
// and holds a save back while it cannot merge the files first, so the page asks it.

/** How long after a change to ask: a little longer than the engine waits before it saves. */
const ASK_MS = 700;
/** How long a change may wait before the page says that something holds the save back. */
export const LATE_MS = 5000;

/** `late` once a change has waited longer than a save takes. */
export type Saving = 'saved' | 'saving' | 'late';

export class SaveWatch {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private since: number | null = null;
  private late = false;
  /** Counts the changes, so an answer from before the last one does not say it is saved. */
  private changes = 0;

  constructor(
    private readonly path: string,
    private readonly tell: (saving: Saving) => void,
  ) {}

  /** The document changed here or elsewhere. */
  changed() {
    this.changes += 1;
    if (this.since === null) {
      this.since = Date.now();
      this.late = false;
      this.tell('saving');
    }
    this.askSoon();
  }

  /** The page has just met the engine, which may still hold back what was changed before. */
  met() {
    void this.ask();
  }

  /** Forget what was waiting: the connection dropped, or the page is done with the deck. */
  stop() {
    clearTimeout(this.timer);
    this.changes += 1;
    this.since = null;
  }

  private askSoon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.ask(), ASK_MS);
  }

  private async ask() {
    const asked = this.changes;
    let saved = false;
    try {
      const q = new URLSearchParams({ deck: this.path });
      const response = await fetch(`/api/deck/saved?${q}`, { cache: 'no-store' });
      saved = response.ok && ((await response.json()) as { saved: boolean }).saved;
    } catch {
      // The engine did not answer: ask again, until the connection is known to be gone.
    }
    if (asked !== this.changes) return;
    if (saved) {
      if (this.since !== null) this.tell('saved');
      this.since = null;
      return;
    }
    if (this.since === null) return this.changed();
    if (!this.late && Date.now() - this.since > LATE_MS) {
      this.late = true;
      this.tell('late');
    }
    this.askSoon();
  }
}

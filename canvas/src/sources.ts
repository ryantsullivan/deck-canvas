// What slides read from elsewhere: the CSVs, drawing modules and pictures of the deck folder, from `GET /api/deck/source`,
// and the live blocks of other canvases (see `blocks.ts`).
//
// Each file is fetched once, then checked again every few seconds while the page is visible, so a
// CSV or module changed on disk redraws the slides that read it. A failed fetch is not kept: the
// next read tries again.
import { Blocks, type Block, type Embed } from './blocks';

export type Fetched = Record<string, unknown>;

const RECHECK_MS = 3000;

type Kind = 'csv' | 'module' | 'picture' | 'facts';

/** The files a slide reads, by path, and whether it cites facts. */
export interface Needs {
  csvs: string[];
  modules: string[];
  pictures: string[];
  facts?: boolean;
}

/** What was read for a slide, as the deck model takes it. */
export interface Read {
  rows: Fetched;
  modules: Fetched;
  pictures: Fetched;
  facts: unknown;
}

export class Sources {
  private files = new Map<string, { text: string; value: unknown }>();
  /** Files that could not be fetched, which are tried again with the others. */
  private missed = new Set<string>();
  private pending = new Map<string, Promise<unknown>>();
  private listeners = new Set<() => void>();
  private timer: ReturnType<typeof setInterval> | undefined;
  /** Bumped when a file the slides read changed. */
  version = 0;

  private blocks = new Blocks(() => this.changed());

  constructor(private readonly deck: string) {}

  private async fetchOne(
    kind: Kind,
    name: string,
  ): Promise<{ text: string; value: unknown } | null> {
    try {
      const q = new URLSearchParams({ deck: this.deck, [kind]: name });
      const response = await fetch(`/api/deck/source?${q}`, { cache: 'no-store' });
      if (!response.ok) return null;
      const text = await response.text();
      const a = JSON.parse(text) as {
        rows?: unknown;
        source?: unknown;
        facts?: unknown;
        picture?: { width: number; height: number; version: string };
        error?: string;
      };
      if (a.picture) {
        const { width, height, version } = a.picture;
        const at = new URLSearchParams({ deck: this.deck, src: name, v: version });
        return { text, value: { width, height, href: `/api/deck/asset?${at}` } };
      }
      // An answer the engine gave (a missing file included) is the file's state; keep it.
      if (a.error !== undefined) return { text, value: { error: a.error } };
      // Kept apart from an error, as a fact may be called `error`.
      if (kind === 'facts') return { text, value: { file: a.facts ?? null } };
      return { text, value: a.rows ?? a.source ?? null };
    } catch {
      return null;
    }
  }

  private get(kind: Kind, name: string): Promise<unknown> {
    const key = `${kind}\n${name}`;
    const known = this.files.get(key);
    if (known) return Promise.resolve(known.value);
    let hit = this.pending.get(key);
    if (!hit) {
      hit = this.fetchOne(kind, name).then((got) => {
        this.pending.delete(key);
        if (!got) {
          this.missed.add(key);
          this.watch();
          return { error: `\`${name}\` could not be fetched` };
        }
        this.files.set(key, got);
        this.watch();
        return got.value;
      });
      this.pending.set(key, hit);
    }
    return hit;
  }

  /** The deck's facts.json: `file` with what it holds, null without one, or `error`. */
  facts(): Promise<unknown> {
    return this.get('facts', 'facts.json');
  }

  /** facts.json as last read, for what cannot wait: as `facts` gives it, or null before it is read. */
  knownFacts(): { file?: unknown; error?: string } | null {
    const known = this.files.get('facts\nfacts.json')?.value;
    return (known as { file?: unknown; error?: string } | undefined) ?? null;
  }

  /** Everything `needs` names, as `render` takes it. */
  async read(needs: Needs): Promise<Read> {
    const pairs = async (kind: Kind, names: string[]) =>
      Object.fromEntries(await Promise.all(names.map(async (n) => [n, await this.get(kind, n)])));
    const [rows, modules, pictures, facts] = await Promise.all([
      pairs('csv', needs.csvs),
      pairs('module', needs.modules),
      pairs('picture', needs.pictures),
      needs.facts ? this.facts() : null,
    ]);
    return { rows, modules, pictures, facts };
  }

  /** The live blocks drawn so far; the slides are drawn again when more are, except for a glance. */
  readBlocks(embeds: Embed[], glance = false): Record<string, Block> {
    if (glance) return this.blocks.glance(embeds);
    if (embeds.length > 0) this.watch();
    return this.blocks.read(embeds);
  }

  private changed() {
    this.version += 1;
    for (const fn of this.listeners) fn();
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getVersion = (): number => this.version;

  private watch() {
    if (this.timer !== undefined) return;
    this.timer = setInterval(() => void this.recheck(), RECHECK_MS);
  }

  /** Read the files again now, such as after the page changed one. */
  async recheck() {
    if (document.visibilityState !== 'visible') return;
    this.blocks.recheck();
    let changed = false;
    await Promise.all(
      [...new Set([...this.files.keys(), ...this.missed])].map(async (key) => {
        const [kind, name] = key.split('\n') as [Kind, string];
        const got = await this.fetchOne(kind, name);
        if (!got) return;
        this.missed.delete(key);
        if (got.text !== this.files.get(key)?.text) {
          this.files.set(key, got);
          changed = true;
        }
      }),
    );
    if (changed) this.changed();
  }

  destroy() {
    clearInterval(this.timer);
    this.listeners.clear();
    this.blocks.destroy();
  }
}

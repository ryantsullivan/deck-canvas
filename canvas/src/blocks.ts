// Live blocks of other canvases on a slide: what the engine draws for each embed, from
// `GET /api/embed`, drawn again when a document it came from changes.
//
// The answer names those documents, and the page listens to each over the WebSocket the canvases
// use. It only needs to hear that something changed, so it reads the kind of each message and
// leaves the document itself alone.

/** An embed on a slide, and the size of its frame in CSS pixels. */
export interface Embed {
  id: string;
  kind: string;
  src: string;
  view?: string;
  w: number;
  h: number;
}

/** A drawn block, as `render` takes it. */
export interface Block {
  svg: string;
  title: string;
}

/** One size of one block. */
interface Kept {
  /** Nothing until it is first drawn. */
  block?: Block;
  live: string[];
  fetching: boolean;
  /** Its source changed since it was asked for, or the engine did not answer. */
  stale: boolean;
  /** When a slide last read it. */
  used: number;
}

/** How long after a change to draw again, so a run of them is drawn once. */
const QUIET_MS = 250;
/** How long to wait before listening again to a document whose connection dropped. */
const RETRY_MS = 4000;
/** How long a size stays after the slides were drawn without it. */
const UNUSED_MS = 5000;

const refOf = (e: Embed) => JSON.stringify([e.kind, e.src, e.view ?? null]);
const sizeOf = (e: Embed) => `${e.w} ${e.h}`;

export class Blocks {
  /** By what is embedded, then by size. */
  private kept = new Map<string, Map<string, Kept>>();
  private heard = new Map<string, () => void>();
  private stale = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private closed = false;
  /** When every slide was last told to draw again, and so to read the sizes it shows. */
  private told = 0;

  /** `redraw` is called when the slides should be drawn again; each then reads its blocks. */
  constructor(private readonly redraw: () => void) {}

  /**
   * The blocks of a slide drawn so far, by element. One not drawn at its size yet comes at another
   * size, or not at all, and `redraw` follows when it is ready.
   */
  read(embeds: Embed[]): Record<string, Block> {
    const out: Record<string, Block> = {};
    for (const e of embeds) {
      const ref = refOf(e);
      const sizes = this.kept.get(ref) ?? new Map<string, Kept>();
      this.kept.set(ref, sizes);
      let own = sizes.get(sizeOf(e));
      const all = [...sizes.values()];
      // One new size at a time, so resizing a frame asks for a few of the sizes on the way. The
      // others are read again when this one is drawn.
      if (!own && !all.some((k) => k.fetching && !k.block)) {
        own = { live: [], fetching: false, stale: false, used: 0 };
        sizes.set(sizeOf(e), own);
        void this.draw(ref, sizeOf(e), own);
      }
      if (own) own.used = Date.now();
      const block = own?.block ?? all.findLast((k) => k.block)?.block;
      if (block) out[e.id] = block;
    }
    return out;
  }

  /** The blocks of a slide at whatever size they are drawn already, asking for none. */
  glance(embeds: Embed[]): Record<string, Block> {
    const out: Record<string, Block> = {};
    for (const e of embeds) {
      const sizes = this.kept.get(refOf(e));
      const block = sizes && [...sizes.values()].findLast((k) => k.block)?.block;
      if (block) out[e.id] = block;
    }
    return out;
  }

  /** Draw one size, and again if its source changed meanwhile, so the newest drawing is kept. */
  private async draw(ref: string, size: string, kept: Kept) {
    if (kept.fetching) {
      kept.stale = true;
      return;
    }
    kept.fetching = true;
    kept.stale = false;
    const got = await this.ask(ref, size);
    kept.fetching = false;
    if (this.closed) return;
    if (!got) {
      // Asked again at the next recheck.
      kept.stale = true;
      return;
    }
    const { svg, title, live } = got;
    kept.live = live;
    if (kept.block?.svg !== svg || kept.block.title !== title) {
      kept.block = { svg, title };
      this.told = Date.now();
      this.redraw();
    }
    for (const key of live) this.listen(key);
    if (kept.stale) void this.draw(ref, size, kept);
  }

  private async ask(ref: string, size: string): Promise<(Block & { live: string[] }) | null> {
    const [kind, src, view] = JSON.parse(ref) as [string, string, string | null];
    const [w, h] = size.split(' ') as [string, string];
    const q = new URLSearchParams({ kind, src, w, h, ...(view === null ? {} : { view }) });
    try {
      const response = await fetch(`/api/embed?${q}`, { cache: 'no-store' });
      return response.ok ? ((await response.json()) as Block & { live: string[] }) : null;
    } catch {
      return null;
    }
  }

  /**
   * Draw every block again, for what no document tells: a file its source reads changed, a missing
   * file or canvas is there by now, or the engine did not answer.
   */
  recheck() {
    const now = Date.now();
    for (const [ref, sizes] of this.kept) {
      for (const [size, kept] of sizes) {
        // The slides have been drawn since and did not read it: nothing shows this size.
        const unused = kept.used < this.told && now - this.told > UNUSED_MS;
        if (unused && !kept.fetching) sizes.delete(size);
        else if (!kept.fetching) void this.draw(ref, size, kept);
      }
      if (sizes.size === 0) this.kept.delete(ref);
    }
  }

  /** A document changed: draw the blocks that came from it again, once it is quiet. */
  private hear(key: string) {
    this.stale.add(key);
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      const keys = this.stale;
      this.stale = new Set();
      for (const [ref, sizes] of this.kept) {
        const from = [...sizes.values()].some((k) => k.live.some((l) => keys.has(l)));
        // Every size, one still on its way too: it may have been drawn before the change.
        if (from) for (const [size, kept] of sizes) void this.draw(ref, size, kept);
      }
    }, QUIET_MS);
  }

  private listen(key: string) {
    if (this.heard.has(key)) return;
    let socket: WebSocket;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const open = () => {
      const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
      socket = new WebSocket(`${scheme}://${location.host}/ws?doc=${encodeURIComponent(key)}`);
      socket.binaryType = 'arraybuffer';
      // It may have changed while nobody listened.
      socket.onopen = () => this.hear(key);
      socket.onmessage = ({ data }: MessageEvent<ArrayBuffer>) => {
        const [type, step] = new Uint8Array(data);
        // A sync message (0) that carries an update (2), in the y-websocket protocol.
        if (type === 0 && step === 2) this.hear(key);
      };
      socket.onclose = () => {
        if (!stopped) retry = setTimeout(open, RETRY_MS);
      };
    };
    open();
    this.heard.set(key, () => {
      stopped = true;
      clearTimeout(retry);
      socket.close();
    });
  }

  destroy() {
    this.closed = true;
    clearTimeout(this.timer);
    for (const stop of this.heard.values()) stop();
    this.heard.clear();
  }
}

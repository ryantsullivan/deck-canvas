// Undo and redo for the person's own edits. Each edit is one transaction with the `person` origin;
// a step keeps the JSON strings it replaced and the ones it wrote, so undoing it puts back only
// what the person changed and never takes away what Claude, a file or another page did since. Steps
// are plain values, not Yjs history, so they outlive a reconnect, which starts a fresh document.
import type * as Y from 'yjs';
import { PERSON, backToReview, isBox, same, within } from './edit';
import type { Element } from './deck';
import { readDeckJson, shiftSuggested } from './slides';

/** The origin of undo and redo, which are the person's too but never a new step. */
export const UNDO = 'person-undo';

export const MAPS = ['deck', 'slides', 'elements', 'notes', 'suggestions'] as const;
type MapName = (typeof MAPS)[number];
type Value = string | undefined;

export interface Change {
  map: MapName;
  key: string;
  before: Value;
  after: Value;
}

/** A change kept outside the document, such as in a drawing module: how to take it back or redo it. */
export interface Act {
  undo: () => Promise<Turned>;
  redo: () => Promise<Turned>;
}

/** What a diagram is drawn from, which the engine sets when a label is typed over. */
export interface Drawn {
  module?: string;
  rev?: string;
}

/** A drawing module to take from one of its texts to another, by the hashes of both. */
export interface Redraw {
  slide: string;
  element: string;
  module: string;
  from: string;
  to: string;
}

interface Step {
  changes: Change[];
  act?: Act;
  /**
   * Steps with one tag in quick succession, such as arrow-key nudges, undo together; those tagged
   * `held …`, the moves of one drag or the words of one field, do however long it takes.
   */
  tag?: string;
  /** Undone as a whole or not at all: its elements moved into or out of each other. */
  whole?: boolean;
  at: number;
}

/**
 * How much of a step went in: a part someone else changed since is left alone. One that `failed` can
 * be tried again.
 */
export type Turned = 'all' | 'some' | 'refused' | 'failed';

const LIMIT = 200;
const TOGETHER_MS = 1000;

/** A diagram that draws from a module of its own now. */
export interface Moved {
  slide: string;
  element: string;
  from: string;
  to: string;
}

export class History {
  private undos: Step[] = [];
  private redos: Step[] = [];
  private doc: Y.Doc | null = null;

  constructor(
    private readonly changed: () => void,
    /**
     * Bring earlier texts of drawing modules back. Answers with the module each diagram draws from
     * then, or null when one changed since.
     */
    private readonly redraw: (drawings: Redraw[]) => Promise<string[] | null>,
    /** Tell the engine that diagrams draw from a module of their own, `to`, instead of `from`. */
    private readonly moved: (diagrams: Moved[]) => Promise<void> = async () => {},
  ) {}

  get canUndo(): boolean {
    return this.undos.length + this.ahead.undos > 0;
  }

  get canRedo(): boolean {
    return this.redos.length + this.ahead.redos > 0;
  }

  /** Follow the person's edits in `doc`, and undo in it from now on. */
  attach(doc: Y.Doc) {
    this.doc = doc;
    const open = new Map<Y.Transaction, Change[]>();
    for (const map of MAPS) {
      doc.getMap(map).observe((event, transaction) => {
        if (transaction.origin !== PERSON) return;
        const list = open.get(transaction) ?? [];
        open.set(transaction, list);
        event.changes.keys.forEach((change, key) => {
          const before = text(change.action === 'add' ? undefined : change.oldValue);
          const after = text(doc.getMap(map).get(key));
          if (before !== after) list.push({ map, key, before, after });
        });
      });
    }
    doc.on('afterTransaction', (transaction: Y.Transaction) => {
      const changes = open.get(transaction);
      open.delete(transaction);
      const { meta } = transaction;
      if (changes?.length)
        this.record(changes, meta.get('tag') as string | undefined, meta.has('whole'));
    });
  }

  private record(changes: Change[], tag?: string, whole = false) {
    const last = this.undos.at(-1);
    const now = Date.now();
    const earlierOf = (c: Change) => last?.changes.find((x) => x.map === c.map && x.key === c.key);
    if (
      tag &&
      last?.tag === tag &&
      (now - last.at < TOGETHER_MS || tag.startsWith('held ')) &&
      this.redos.length === 0 &&
      // A change someone else made in between keeps the steps apart, so undo never takes it back.
      changes.every((c) => !earlierOf(c) || means(earlierOf(c)!.after, c.before))
    ) {
      for (const c of changes) {
        const earlier = earlierOf(c);
        if (earlier) earlier.after = c.after;
        else last.changes.push(c);
      }
      last.at = now;
      // Typed and taken out again: nothing is left to undo.
      if (last.changes.every((c) => means(c.before, c.after))) this.undos.pop();
    } else {
      this.undos.push({ changes, tag, whole, at: now });
      if (this.undos.length > LIMIT) this.undos.shift();
    }
    this.redos = [];
    this.changed();
  }

  /**
   * Keep a change made outside the document as a step of its own, as soon as it is asked for, so it
   * keeps its place among the others. Returns how to forget it, when it could not be made: what was
   * undone before it can then be redone again, unless there was another edit since.
   */
  did(act: Act): () => void {
    const step: Step = { changes: [], act, at: 0 };
    this.undos.push(step);
    if (this.undos.length > LIMIT) this.undos.shift();
    const { redos } = this;
    this.redos = [];
    this.changed();
    return () => {
      if (this.undos.at(-1) === step && this.redos.length === 0) this.redos = redos;
      this.undos = this.undos.filter((s) => s !== step);
      this.changed();
    };
  }

  /**
   * A label typed over changed what a diagram is drawn from. The steps around it take that on, so
   * they still fit the element, and never bring an old drawing back with it.
   */
  redrawn(slide: string, element: string, before: Drawn, after: Drawn) {
    const swap = (value: Value) => drawnFrom(value, element, before, after);
    const steps = [...this.undos, ...this.redos, ...(this.turning ? [this.turning] : [])];
    for (const step of steps)
      for (const c of step.changes)
        if (c.map === 'elements' && c.key.startsWith(`${slide}/`)) {
          c.before = swap(c.before);
          c.after = swap(c.after);
        }
  }

  /** Undo the last edit: `some` or `refused` when part or all of it changed since and was left. */
  undo(): Turned | Promise<Turned> {
    return this.turn('undos', 'redos', (c) => ({ ...c, before: c.after, after: c.before }));
  }

  /** Do the last undone edit again. */
  redo(): Turned | Promise<Turned> {
    return this.turn('redos', 'undos', (c) => c);
  }

  /** The step outside the document that is being undone or redone; the next waits for it. */
  private busy: Promise<Turned> | null = null;
  /**
   * What the turns still going, and those waiting for them, will add to each list or take from it, so
   * a redo pressed right after its undo is not lost.
   */
  private readonly ahead = { undos: 0, redos: 0 };
  /** The step being undone or redone. */
  private turning: Step | null = null;

  private turn(
    from: 'undos' | 'redos',
    to: 'undos' | 'redos',
    way: (c: Change) => Change,
  ): Turned | Promise<Turned> {
    if (this.busy) {
      this.ahead[from]--;
      this.ahead[to]++;
      const waited = this.busy.then((done) => {
        this.ahead[from]++;
        this.ahead[to]--;
        if (this.busy || this[from].length) return this.turn(from, to, way);
        // The step waited for did not land, so there is nothing to turn, and its answer stands.
        this.changed();
        return done;
      });
      this.changed();
      return waited;
    }
    const step = this[from].pop();
    if (!step || !this.doc) return 'refused';
    this.ahead[to]++;
    if (step.act) {
      this.busy = step.act[from === 'undos' ? 'undo' : 'redo']().then((done) => {
        this.busy = null;
        this.ahead[to]--;
        if (done === 'all') this[to].push(step);
        if (done === 'failed') this[from].push(step);
        this.changed();
        return done;
      });
      this.changed();
      return this.busy;
    }
    this.turning = step;
    const finish = (done: Turned) => {
      this.turning = null;
      this.ahead[to]--;
      // A refused step wrote nothing, so there is nothing to turn back. Without its tag, later quick
      // edits start a step of their own.
      if (done === 'failed') this[from].push(step);
      else if (done !== 'refused')
        this[to].push({ changes: step.changes, whole: step.whole, at: 0 });
      this.changed();
      return done;
    };
    const done = this.write(step.changes.map(way), UNDO, step.whole);
    if (typeof done === 'string') return finish(done);
    this.changed();
    return done.then(finish);
  }

  /**
   * Take back a change of Claude's, as an edit of the person's: their own undo brings it back. What
   * changed since is left alone.
   */
  takeBack(changes: Change[]): Turned | Promise<Turned> {
    if (this.busy) return this.busy.then(() => this.takeBack(changes));
    return this.write(
      changes.map((c) => ({ ...c, before: c.after, after: c.before })),
      PERSON,
      regrouped(changes),
    );
  }

  /** Write a step into the document, after the drawings it changes have gone the same way. */
  private write(changes: Change[], origin: string, whole = false): Turned | Promise<Turned> {
    const stands = (c: Change) => means(text(this.doc?.getMap(c.map).get(c.key)), c.before);
    const put = (changes: Change[]): Turned => {
      if (!this.doc) return 'refused';
      const torn = whole && !changes.filter((c) => c.map === 'elements').every(stands);
      return torn ? 'refused' : apply(this.doc, changes, origin, whole);
    };
    const drawings = changes.filter((c) => c.map === 'elements' && stands(c)).flatMap(redrawn);
    if (drawings.length === 0) return put(changes);
    const { doc } = this;
    const work = async (): Promise<Turned> => {
      let modules: string[] | null;
      try {
        modules = await this.redraw(drawings);
      } catch {
        return 'failed';
      }
      if (!modules) return 'refused';
      // A diagram whose module another one draws from too has one of its own now.
      const own = drawings.map((d, i) => ({ ...d, now: modules[i] ?? d.module }));
      const putBack = async (left: typeof own) => {
        const back = left.filter((d) => d.now === d.module);
        if (back.length > 0)
          await this.redraw(back.map((d) => ({ ...d, from: d.to, to: d.from }))).catch(() => null);
      };
      // The connection dropped meanwhile, and the new document is still empty.
      if (this.doc !== doc) {
        await putBack(own);
        return 'failed';
      }
      const done = put(
        changes.map((c) =>
          own.reduce(
            (c, d) =>
              c.map === 'elements' && c.key.startsWith(`${d.slide}/`)
                ? {
                    ...c,
                    after: drawnFrom(
                      c.after,
                      d.element,
                      { ...d, rev: d.to },
                      { module: d.now, rev: d.to },
                    ),
                  }
                : c,
            c,
          ),
        ),
      );
      /** What the document has the diagram drawn from now. */
      const drawn = ({ slide, element }: Redraw) =>
        [...(this.doc?.getMap('elements').entries() ?? [])]
          .filter(([key]) => key.startsWith(`${slide}/`))
          .map(([, value]) => diagrams(text(value)).get(element))
          .find((d) => d !== undefined);
      // Earlier steps follow a diagram to its own module, unless it was left where it was.
      const moved = own.filter((d) => d.now !== d.module && drawn(d)?.module === d.now);
      for (const d of moved)
        this.redrawn(
          d.slide,
          d.element,
          { module: d.module, rev: d.to },
          { module: d.now, rev: d.to },
        );
      // A diagram someone changed in the meantime keeps the drawing it names.
      await putBack(own.filter((d) => drawn(d)?.rev !== d.to));
      if (moved.length > 0)
        await this.moved(
          moved.map((d) => ({ slide: d.slide, element: d.element, from: d.module, to: d.now })),
        ).catch(() => {});
      return done;
    };
    this.busy = work().finally(() => (this.busy = null));
    return this.busy;
  }
}

/**
 * An element with the diagram `id` in it drawn `after` where it was drawn `before`. When it has a
 * module of its own now, it has it with its other texts too.
 */
function drawnFrom(value: Value, id: string, before: Drawn, after: Drawn): Value {
  if (!value?.includes(JSON.stringify(id))) return value;
  return JSON.stringify(JSON.parse(value), (_, v: unknown) => {
    const e = v as ({ id?: string } & Drawn) | null;
    if (typeof e !== 'object' || e?.id !== id || e.module !== before.module) return v;
    return e.rev === before.rev ? { ...e, ...after } : { ...e, module: after.module };
  });
}

/** The diagrams in an element, by id: itself, or those inside a group. */
function diagrams(value: Value): Map<string, Drawn> {
  const found = new Map<string, Drawn>();
  if (!value?.includes('"rev"')) return found;
  JSON.parse(value, (_, v: unknown) => {
    const e = v as ({ id?: string; type?: string } & Drawn) | null;
    if (typeof e === 'object' && e?.type === 'diagram' && e.id) found.set(e.id, e);
    return v;
  });
  return found;
}

/** The drawings whose module holds another text after a change to an element. */
function redrawn({ key, before, after }: Change): Redraw[] {
  const was = diagrams(before);
  return [...diagrams(after)].flatMap(([element, to]) => {
    const from = was.get(element);
    if (!from?.rev || !to.rev || !to.module) return [];
    if (from.module !== to.module || from.rev === to.rev) return [];
    const slide = key.split('/')[0]!;
    return [{ slide, element, module: to.module, from: from.rev, to: to.rev }];
  });
}

/** Whether a change moved elements into a group or out of one, so it goes back whole or not at all. */
function regrouped(changes: Change[]): boolean {
  const places = (side: 'before' | 'after') => {
    const at = new Map<string, string>();
    for (const c of changes) {
      if (c.map !== 'elements' || c[side] === undefined) continue;
      const slide = c.key.split('/')[0]!;
      for (const id of within([JSON.parse(c[side]) as Element])) at.set(`${slide}/${id}`, c.key);
    }
    return at;
  };
  const after = places('after');
  return [...places('before')].some(([id, key]) => after.has(id) && after.get(id) !== key);
}

function text(value: unknown): Value {
  return typeof value === 'string' ? value : undefined;
}

function means(a: Value, b: Value): boolean {
  if (a === b) return true;
  if (a === undefined || b === undefined) return false;
  try {
    const [x, y] = [JSON.parse(a) as unknown, JSON.parse(b) as unknown];
    return same(x, y) || same(unhashed(x, y), unhashed(y, x));
  } catch {
    return false;
  }
}

/**
 * An element without the hashes of drawings that `other` does not give. A diagram gets one when its
 * module is first changed by a tool, which is no change to the element.
 */
function unhashed(value: unknown, other: unknown): unknown {
  if (typeof value !== 'object' || typeof other !== 'object' || !value || !other) return value;
  const [v, o] = [value as Record<string, unknown>, other as Record<string, unknown>];
  if (Array.isArray(v)) return v.map((x, i) => unhashed(x, o[i]));
  if (v.type !== 'diagram' && !Array.isArray(v.children)) return v;
  const { rev, children, ...rest } = v;
  if (rev !== undefined && o.rev !== undefined) rest.rev = rev;
  if (children !== undefined) rest.children = unhashed(children, o.children);
  return rest;
}

/**
 * What a box is after the step, when someone changed something else in it since; undefined when
 * nothing of the step can be taken. `whole` is false when a part of it was left alone.
 */
function innerMerged(
  { before, after }: Change,
  now: Value,
): { text: string; whole: boolean } | null {
  if (!before || !after || !now) return null;
  const read = (value: string) => JSON.parse(value) as Element;
  const [was, to, current] = [read(before), read(after), read(now)];
  if (![was, to, current].every(isBox)) return null;
  let [whole, some] = [true, false];
  const held = (e: Element) => e.children as Element[];
  const own = ({ children: _, ...e }: Element) => e;
  const ids = (e: Element) => held(e).map((c) => c.id);
  const merge = (b: Element, a: Element, n: Element): Element => {
    if (same(b, a)) return n;
    if (same(n, b)) {
      some = true;
      return a;
    }
    if (![b, a, n].every(isBox)) {
      whole = false;
      return n;
    }
    let mine: object = own(n);
    if (!same(own(b), own(a))) {
      if (same(own(n), own(b))) {
        mine = own(a);
        some = true;
      } else whole = false;
    }
    const of = (e: Element, id: string) => held(e).find((c) => c.id === id);
    // Others put something in or took it out: what the step put elsewhere there stays as it is.
    const moves = !same(ids(b), ids(a));
    const takes = moves && same(ids(n), ids(b));
    if (moves && !takes) whole = false;
    if (takes) some = true;
    const children = held(takes ? a : n).map((c) => {
      const [x, y, z] = [of(b, c.id), of(a, c.id), of(n, c.id)];
      return x && y && z ? merge(x, y, z) : c;
    });
    return { ...(mine as Element), children };
  };
  const out = merge(was, to, current);
  const all = within([out]);
  // Something moved from one box to another would be in both, or in none.
  const lost = within([current]).some((id) => !all.includes(id) && within([to]).includes(id));
  const torn = lost || new Set(all).size !== all.length;
  return some && !torn ? { text: JSON.stringify(out), whole } : null;
}

/** Take each change's value from `before` to `after` where the document still allows it. */
function apply(doc: Y.Doc, changes: Change[], origin: string, all: boolean): Turned {
  const current = (map: MapName, key: string) => text(doc.getMap(map).get(key));
  const slides = changes.filter((c) => c.map === 'slides');
  // A slide someone else has worked on since is not taken away with their work.
  for (const c of slides.filter((s) => s.after === undefined)) {
    const mine = changes.filter((x) => x.map === 'elements' && x.key.startsWith(`${c.key}/`));
    const keys = [...doc.getMap('elements').keys()].filter((k) => k.startsWith(`${c.key}/`));
    const touched =
      !means(current('slides', c.key), c.before) ||
      !means(
        current('notes', c.key),
        changes.find((x) => x.map === 'notes' && x.key === c.key)?.before,
      ) ||
      keys.some((k) => !means(current('elements', k), mine.find((x) => x.key === k)?.before));
    if (touched) return 'refused';
  }
  /**
   * The slide this step starts from, without the elements it takes out that someone has worked on
   * since: those stay, and so does their place in the slide.
   */
  const keeping = (c: Change): string => {
    const kept = changes
      .filter((x) => x.map === 'elements' && x.key.startsWith(`${c.key}/`))
      .filter((x) => x.after === undefined && !means(current('elements', x.key), x.before))
      .map((x) => x.key.slice(c.key.length + 1));
    const slide = JSON.parse(c.before!) as { elements?: string[] };
    if (kept.length === 0 || !slide.elements) return c.before!;
    return JSON.stringify({ ...slide, elements: slide.elements.filter((e) => !kept.includes(e)) });
  };
  let whole = true;
  /** Whether the deck itself changed, not only what is suggested for it. */
  let wrote = false;
  doc.transact((transaction) => {
    // What went whole is undone whole.
    if (all) transaction.meta.set('whole', true);
    const before = readDeckJson(doc).slides;
    for (const c of changes) {
      const map = doc.getMap(c.map);
      const now = current(c.map, c.key);
      let next: Value;
      if ((c.map === 'deck' || c.map === 'slides') && now && c.before && c.after) {
        const out = merged(c.map === 'slides' ? keeping(c) : c.before, c.after, now);
        next = out.text;
        if (!out.whole) whole = false;
      } else if (c.map === 'suggestions' && now && shifted(c, now)) {
        next = shifted(c, now)!;
      } else if (means(now, c.before)) {
        next = c.after;
      } else {
        // A box can hold most of a slide, where others go on with the rest of it.
        const inner = c.map === 'elements' ? innerMerged(c, now) : undefined;
        if (!inner?.whole) whole = false;
        if (!inner) continue;
        next = inner.text;
      }
      // An element of a slide that has gone stays gone.
      if (c.map === 'elements' && next !== undefined) {
        const slide = c.key.split('/')[0]!;
        const back = slides.some((s) => s.key === slide && s.after !== undefined);
        if (!back && current('slides', slide) === undefined) {
          whole = false;
          continue;
        }
      }
      if (next === now) continue;
      if (next === undefined) map.delete(c.key);
      else map.set(c.key, next);
      if (c.map !== 'suggestions') wrote = true;
    }
    // Suggestions made since the step move along with the slides it puts in and takes out; the
    // others moved by what the step recorded.
    const after = readDeckJson(doc).slides;
    const known = new Set(changes.filter((c) => c.map === 'suggestions').map((c) => c.key));
    for (let i = before.length - 1; i >= 0; i--)
      if (!after.includes(before[i]!)) shiftSuggested(doc, i, -1, known);
    after.forEach((id, i) => {
      if (!before.includes(id)) shiftSuggested(doc, i, 1, known);
    });
    if (wrote) backToReview(doc);
  }, origin);
  return whole ? 'all' : 'some';
}

/** A suggested slide moved along with the slides around it: `now`, moved as far as the step moved it. */
function shifted(c: Change, now: string): string | null {
  if (!c.before || !c.after) return null;
  const [b, a, n] = [c.before, c.after, now].map((t) => JSON.parse(t) as { at?: number });
  if (![b, a, n].every((s) => typeof s?.at === 'number')) return null;
  if (!same({ ...b, at: 0 }, { ...a, at: 0 })) return null;
  return JSON.stringify({ ...n, at: n!.at! + a!.at! - b!.at! });
}

type Fields = Record<string, unknown>;

/**
 * `now` with what changed between `before` and `after`, field by field, and lists item by item;
 * `whole` is false when some of it changed since and was left alone.
 */
function merged(before: string, after: string, now: string): { text: string; whole: boolean } {
  let whole = true;
  const [b, a, out] = [before, after, now].map((t) => JSON.parse(t) as Fields) as [
    Fields,
    Fields,
    Fields,
  ];
  for (const key of new Set([...Object.keys(b), ...Object.keys(a)])) {
    // Approval is given again, never brought back by an undo.
    if (key === 'review' || same(b[key], a[key])) continue;
    if (same(out[key], b[key])) {
      if (a[key] === undefined) delete out[key];
      else out[key] = a[key];
    } else if (isIds(b[key] ?? []) && isIds(a[key] ?? []) && isIds(out[key] ?? [])) {
      const list = mergeIds(
        (b[key] ?? []) as string[],
        (a[key] ?? []) as string[],
        (out[key] ?? []) as string[],
      );
      out[key] = list.ids;
      if (!list.whole) whole = false;
    } else if (isKeyed(b[key] ?? []) && isKeyed(a[key] ?? []) && isKeyed(out[key] ?? [])) {
      const [was, will, has] = [b, a, out].map((f) => (f[key] ?? []) as Keyed[]) as [
        Keyed[],
        Keyed[],
        Keyed[],
      ];
      const ids = (list: Keyed[]) => list.map((x) => x.id);
      const list = mergeIds(ids(was), ids(will), ids(has));
      if (!list.whole) whole = false;
      const next = list.ids.map((id) => {
        const [x, y, z] = [was, will, has].map((l) => l.find((k) => k.id === id));
        if (!z || (y && same(x, z))) return y ?? z;
        if (!same(x, y)) whole = false;
        return z;
      });
      if (next.length > 0) out[key] = next;
      else delete out[key];
    } else {
      whole = false;
    }
  }
  return { text: JSON.stringify(out), whole };
}

type Keyed = { id: string };

/** A list of things with ids, such as the deck's tweaks. */
function isKeyed(v: unknown): v is Keyed[] {
  return Array.isArray(v) && v.every((x) => typeof (x as Keyed | null)?.id === 'string');
}

function isIds(v: unknown): v is string[] {
  return Array.isArray(v) && v.every((x) => typeof x === 'string');
}

/**
 * The list `now` with the items taken out, put in and moved between `before` and `after`; `whole`
 * is false when someone moved them since, and their order stands.
 */
export function mergeIds(
  before: string[],
  after: string[],
  now: string[],
): { ids: string[]; whole: boolean } {
  const list = now.filter((id) => !(before.includes(id) && !after.includes(id)));
  // Items all three hold move among the places they have, if nobody moved them since.
  const held = (id: string) => before.includes(id) && after.includes(id);
  const mine = list.filter(held);
  const was = before.filter((id) => mine.includes(id));
  const order = after.filter((id) => mine.includes(id));
  const whole = same(was, order) || same(mine, was) || same(mine, order);
  if (same(mine, was)) {
    list.forEach((id, i) => {
      if (held(id)) list[i] = order.shift()!;
    });
  }
  after.forEach((id, i) => {
    if (before.includes(id) || list.includes(id)) return;
    const neighbour = after
      .slice(0, i)
      .reverse()
      .find((x) => list.includes(x));
    list.splice(neighbour === undefined ? 0 : list.indexOf(neighbour) + 1, 0, id);
  });
  return { ids: list, whole };
}

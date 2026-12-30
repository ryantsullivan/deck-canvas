// The person's edits, written into the live document the way the engine stores them: each
// top-level element is one JSON string in `elements` under `<slide>/<element>`, and the slide's
// entry in `slides` lists its elements in drawing order. Every edit is one transaction with the
// `person` origin, so undo and presence can tell the person's changes from Claude's.
import type * as Y from 'yjs';
import type { Deck, Element, Slide } from './deck';

export const PERSON = 'person';

/**
 * Run one edit of the person's as one transaction, which is one step of undo. Edits with the same
 * `tag` in quick succession, such as arrow-key nudges, undo together. A change to an approved deck
 * sends it back to review, as Claude's changes do, so approval always means the deck as checked. A
 * `whole` edit moves elements into or out of each other, so it is undone all together or not at all.
 */
export function person(doc: Y.Doc, change: () => void, tag?: string, whole = false) {
  doc.transact((transaction) => {
    if (tag) transaction.meta.set('tag', tag);
    if (whole) transaction.meta.set('whole', true);
    change();
    backToReview(doc);
  }, PERSON);
}

/** An approved deck that changed is in review again. */
export function backToReview(doc: Y.Doc) {
  const map = doc.getMap('deck');
  const text = map.get('json');
  if (typeof text !== 'string' || !text.includes('approved')) return;
  const deck = JSON.parse(text) as Deck;
  if (deck.review === 'approved') map.set('json', JSON.stringify({ ...deck, review: 'inReview' }));
}

/** Page size in inches, as the deck model lays out. */
export const PAGE_W = 13.333;
export const PAGE_H = 7.5;

/** Positions snap to an eighth of an inch. */
export const SNAP = 0.125;

export function snap(n: number): number {
  return Math.round(n / SNAP) * SNAP;
}

/** A length as it is written, to a ten-thousandth of an inch, without the dust of arithmetic. */
export function near(n: number): number {
  return Math.round(n * 1e4) / 1e4;
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** A box moved no further than it takes to be on the page. */
export function keepWithin(box: Box): Box {
  const into = (at: number, size: number, page: number) =>
    Math.min(Math.max(0, at), Math.max(0, page - size));
  return { ...box, x: into(box.x, box.w, PAGE_W), y: into(box.y, box.h, PAGE_H) };
}

/** The box around some boxes. */
export function around(boxes: Box[]): Box | null {
  if (boxes.length === 0) return null;
  const x = Math.min(...boxes.map((b) => b.x));
  const y = Math.min(...boxes.map((b) => b.y));
  const r = Math.max(...boxes.map((b) => b.x + b.w));
  const b = Math.max(...boxes.map((b) => b.y + b.h));
  return { x, y, w: r - x, h: b - y };
}

/** Write whole elements of a slide, each where it is: on its own, or in a box. */
export function setElements(doc: Y.Doc, slide: string, elements: Element[], tag?: string) {
  const map = doc.getMap('elements');
  /** The key of what holds an element, and that as it is now, with what was just written. */
  const holder = (id: string): [string, Element] | undefined => {
    for (const [key, value] of map.entries()) {
      if (!key.startsWith(`${slide}/`) || typeof value !== 'string') continue;
      if (!value.includes(JSON.stringify(id))) continue;
      const top = JSON.parse(value) as Element;
      if (findElement([top], id)) return [key, top];
    }
    return undefined;
  };
  person(
    doc,
    () => {
      for (const e of elements) {
        const inside = map.has(`${slide}/${e.id}`) ? undefined : holder(e.id);
        const [key, now] = inside ? [inside[0], withInner(inside[1], e)] : [`${slide}/${e.id}`, e];
        map.set(key, JSON.stringify(now));
      }
    },
    tag,
  );
}

/** Write a slide's speaker notes, or take them away when nothing is left of them. */
export function setNotes(doc: Y.Doc, slide: string, text: string, tag = `notes ${slide}`) {
  const notes = doc.getMap('notes');
  const next = text.trim() ? `${text.trimEnd()}\n` : '';
  const now = notes.get(slide);
  // Nothing written means no step to undo, and an approved deck stays approved.
  if (next.trimEnd() === (typeof now === 'string' ? now.replace(/\r\n?/g, '\n').trimEnd() : ''))
    return;
  const write = () => (next ? notes.set(slide, next) : notes.delete(slide));
  person(doc, write, tag);
}

/**
 * The elements that share a zone with the ones about to be given a box, in the boxes they are drawn
 * in. Without one, those left in the zone would spread over the room that comes free.
 */
export function keepNeighbours(slide: Slide, ids: string[], places: Map<string, Box>): Element[] {
  const stacked = (e: Element) => typeof e.zone === 'string' && !e.box && e.type !== 'connector';
  const zones = new Set(
    slide.elements.filter((e) => ids.includes(e.id) && stacked(e)).map((e) => e.zone),
  );
  return slide.elements.flatMap((e) => {
    const box = places.get(e.id);
    const kept = box && stacked(e) && zones.has(e.zone) && !ids.includes(e.id);
    return kept ? [placed(e, box)] : [];
  });
}

/** The ids of elements and of everything inside them. */
export function within(elements: Element[]): string[] {
  return elements.flatMap((e) => [
    e.id,
    ...within(Array.isArray(e.children) ? (e.children as Element[]) : []),
  ]);
}

type End = { element?: string; x?: number; y?: number };

/** Leave out the connectors that join something in `gone`, inside groups too. */
function unjoined(elements: Element[], gone: Set<string>): Element[] {
  const joins = (end: unknown) => gone.has((end as End | undefined)?.element ?? '');
  return elements
    .filter((e) => e.type !== 'connector' || !(joins(e.from) || joins(e.to)))
    .map((e) => {
      if (!Array.isArray(e.children)) return e;
      const children = unjoined(e.children as Element[], gone);
      const kept =
        children.length === e.children.length &&
        children.every((c, i) => c === (e.children as Element[])[i]);
      return kept ? e : { ...e, children };
    });
}

/** What stays of a place in a grid, for the others to stay in theirs. */
const PLACE = /^(grid-|column$|row$)/;

/**
 * Elements without the ones with these ids, in boxes too. What stands in a row closes up; in a grid
 * the place stays empty, or everything after it would move to another one. A box that only held what
 * went goes with it.
 */
function without(elements: Element[], ids: string[], grids: Set<string>): Element[] {
  return elements.flatMap((e) => {
    if (ids.includes(e.id)) return [];
    if (!isBox(e)) return [e];
    const held = childrenOf(e);
    const children = grids.has(e.id)
      ? held.map((c) => (ids.includes(c.id) ? emptied(c) : c))
      : held;
    const left = without(children, ids, grids);
    if (left.length === held.length && left.every((c, i) => c === held[i])) return [e];
    const bare = left.length === 0 && !e.class && !e.style;
    return bare ? [] : [{ ...e, children: left }];
  });
}

/** The place in a grid that something was in. */
function emptied(e: Element): Element {
  const style = Object.entries((e.style as object | undefined) ?? {}).filter(([k]) =>
    PLACE.test(k),
  );
  return {
    id: `${e.id}-was`,
    type: 'box',
    children: [],
    ...(style.length > 0 ? { style: Object.fromEntries(style) } : {}),
  };
}

/**
 * Take elements out of a slide, on their own or in a box, with the connectors that joined them.
 * `grids` are the boxes that put what they hold in a grid.
 */
export function removeElements(doc: Y.Doc, on: Slide, ids: string[], grids: string[] = []) {
  const slide = on.id;
  const slides = doc.getMap('slides');
  const elements = doc.getMap('elements');
  const all = within(on.elements);
  const rest = without(on.elements, ids, new Set(grids));
  const stay = new Set(within(rest));
  const gone = new Set(all.filter((id) => !stay.has(id)));
  const left = new Map(unjoined(rest, gone).map((e) => [e.id, e]));
  const out = on.elements.filter((e) => !left.has(e.id)).map((e) => e.id);
  person(doc, () => {
    const text = slides.get(slide);
    if (typeof text === 'string' && out.length > 0) {
      const meta = JSON.parse(text) as { elements: string[] };
      meta.elements = meta.elements.filter((e) => !out.includes(e));
      slides.set(slide, JSON.stringify(meta));
    }
    for (const id of out) elements.delete(`${slide}/${id}`);
    for (const e of on.elements) {
      const now = left.get(e.id);
      if (now && now !== e) elements.set(`${slide}/${e.id}`, JSON.stringify(now));
    }
  });
}

const childrenOf = (e: Element) => (Array.isArray(e.children) ? (e.children as Element[]) : []);

/** Whether an element puts what it holds in rows, columns or a grid. Each of those is its own. */
export const isBox = (e: Element): boolean => e.type === 'box' && Array.isArray(e.children);

/** Whether an element stands where the rows and columns around it put it, or did before it was moved. */
export const isFlowing = (e: Element): boolean =>
  e.zone === undefined && !e.box && e.type !== 'connector';

/** A place a person gave something that stood in rows and columns. */
export interface Moved extends Box {
  /** The others fill the room it left. */
  closed?: boolean;
}

export const movedTo = (e: Element | undefined): Moved | undefined => e?.moved as Moved | undefined;

/** Everything on a slide that is picked on its own: a box and what it holds, and a group as one. */
export function parts(elements: Element[]): Element[] {
  return elements.flatMap((e) => (isBox(e) ? [e, ...parts(childrenOf(e))] : [e]));
}

const known = new WeakMap<Slide, Map<string, Element[]>>();

/** The boxes around the part an id belongs to, the outer one first, and the part. */
export function wayTo(slide: Slide, id: string): Element[] {
  let ways = known.get(slide);
  if (!ways) {
    known.set(slide, (ways = new Map<string, Element[]>()));
    const walk = (list: Element[], over: Element[]) => {
      for (const e of list) {
        const way = [...over, e];
        if (isBox(e)) walk(childrenOf(e), way);
        for (const inner of isBox(e) ? [e.id] : within([e])) ways!.set(inner, way);
      }
    };
    walk(slide.elements, []);
  }
  return ways.get(id) ?? [];
}

/** The part an id belongs to: itself, or the group that holds it. */
export const partOf = (slide: Slide, id: string): Element | undefined => wayTo(slide, id).at(-1);

const rounded = (b: Box): Box => ({ x: near(b.x), y: near(b.y), w: near(b.w), h: near(b.h) });

/** The element in a box of its own on the page. One from a zone keeps it, and with it the look of the zone. */
export function boxed(e: Element, box: Box): Element {
  const { moved: _place, ...rest } = e;
  return { ...rest, box: rounded(box) } as Element;
}

/**
 * The element placed in `box`. One that stands in rows and columns leaves them and keeps its room
 * there. `from` is where it was: what else was moved to a place on it goes along.
 */
export function placed(e: Element, box: Box, from?: Box): Element {
  if (!isFlowing(e)) return boxed(e, box);
  const moved = { ...rounded(box), ...(movedTo(e)?.closed ? { closed: true } : {}) };
  const by = from && { x: box.x - from.x, y: box.y - from.y };
  return { ...(by && isBox(e) ? carried(e, from, by) : e), moved };
}

const isIn = (b: Box, a: Box) =>
  b.x + b.w / 2 >= a.x &&
  b.x + b.w / 2 <= a.x + a.w &&
  b.y + b.h / 2 >= a.y &&
  b.y + b.h / 2 <= a.y + a.h;

/**
 * A box with what stands on it at a place of its own, and the ends of its lines there, moved by as much
 * as the box. With no place it was `on`, all of them are.
 */
export function carried(e: Element, on: Box | null, by: { x: number; y: number }): Element {
  const children = childrenOf(e).map((c) => {
    if (c.type === 'connector') {
      const end = (at: { x: number; y: number }) =>
        !on || isIn({ ...at, w: 0, h: 0 }, on) ? { x: at.x + by.x, y: at.y + by.y } : at;
      return movedEnds(c, end) ?? c;
    }
    const at = movedTo(c);
    const inner = isBox(c) ? carried(c, on, by) : c;
    if (!at || (on && !isIn(at, on))) return inner;
    return { ...inner, moved: { ...at, x: near(at.x + by.x), y: near(at.y + by.y) } };
  });
  return { ...e, children };
}

/**
 * An element for a row, a column or a grid. One from a box of its own is as large as it was, but for
 * words, which take the room they need.
 */
function inRow(e: Element): Element {
  const { box, ...rest } = unmoved(e) as Element & { box?: Box };
  const style = { ...(e.style as Record<string, unknown> | undefined) };
  if (!box || e.type === 'text' || style.width || style.height) return rest as Element;
  const px = (inches: number) => `${Math.round(inches * 96)}px`;
  return { ...rest, style: { ...style, width: px(box.w), height: px(box.h) } } as Element;
}

/** The element where its row, column or grid puts it again. */
export function unmoved(e: Element): Element {
  const { moved: _place, ...rest } = e;
  return rest as Element;
}

/** The slide with a part in another place in the rows and columns: before `before`, or last in `into`. */
export function rowed(slide: Slide, id: string, into: string | null, before: string | null): Slide {
  const e = findElement(slide.elements, id);
  if (!e || id === before) return slide;
  const put = (list: Element[]) => {
    const rest = list.filter((x) => x.id !== id);
    const at = before === null ? rest.length : rest.findIndex((x) => x.id === before);
    return rest.toSpliced(at < 0 ? rest.length : at, 0, inRow(e));
  };
  const walk = (list: Element[], own: string | null): Element[] => {
    const next = list
      .filter((x) => x.id !== id)
      .map((x) => {
        if (!isBox(x)) return x;
        const held = childrenOf(x);
        const children = walk(held, x.id);
        return children.length === held.length && children.every((c, i) => c === held[i])
          ? x
          : { ...x, children };
      });
    return own === into ? put(next) : next;
  };
  return { ...slide, elements: walk(slide.elements, null) };
}

/** A connector with its free ends moved; null when both ends follow elements. */
export function movedLine(e: Element, d: { x: number; y: number }): Element | null {
  return movedEnds(e, (at) => ({ x: at.x + d.x, y: at.y + d.y }));
}

/** The free ends of a connector somewhere else; null when both ends follow elements. */
export function movedEnds(e: Element, to: (at: { x: number; y: number }) => End): Element | null {
  const move = (end: unknown): End | null => {
    const at = end as End;
    if (typeof at?.x !== 'number' || typeof at.y !== 'number') return null;
    const { x, y } = to({ x: at.x, y: at.y });
    return { ...at, x: near(x!), y: near(y!) };
  };
  const [from, end] = [move(e.from), move(e.to)];
  return from || end ? { ...e, from: from ?? e.from, to: end ?? e.to } : null;
}

/** The least a box around others is made, so that none of them gets smaller than `least`. */
export function leastAround(whole: Box, boxes: Box[], least: number): { w: number; h: number } {
  const of = (side: 'w' | 'h') =>
    whole[side] * Math.max(0, ...boxes.map((b) => Math.min(1, least / (b[side] || least))));
  return { w: of('w'), h: of('h') };
}

/** A box, or a point, where it is once the box around it and others goes from `whole` to `to`. */
export function stretched<B extends { x: number; y: number; w?: number; h?: number }>(
  b: B,
  whole: Box,
  to: Box,
): B {
  const [wide, tall] = [to.w / (whole.w || 1), to.h / (whole.h || 1)];
  const next = { ...b, x: to.x + (b.x - whole.x) * wide, y: to.y + (b.y - whole.y) * tall };
  if (b.w !== undefined) next.w = b.w * wide;
  if (b.h !== undefined) next.h = b.h * tall;
  return next;
}

/** The element with this id, in a group too. */
export function findElement(elements: Element[], id: string): Element | undefined {
  for (const e of elements) {
    if (e.id === id) return e;
    const inner = Array.isArray(e.children) && findElement(e.children as Element[], id);
    if (inner) return inner;
  }
  return undefined;
}

/** `e` with `next` in the place of the element that has its id: itself, or one inside it. */
export function withInner(e: Element, next: Element): Element {
  if (e.id === next.id) return next;
  if (!Array.isArray(e.children)) return e;
  return { ...e, children: (e.children as Element[]).map((c) => withInner(c, next)) };
}

/** Whether two JSON values mean the same, whatever the order of their keys. */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || !a || !b) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const [x, y] = [a as Record<string, unknown>, b as Record<string, unknown>];
  const keys = Object.keys(x);
  return keys.length === Object.keys(y).length && keys.every((k) => k in y && same(x[k], y[k]));
}

/** Choose how a slide comes in when presenting; null for no transition. */
export function setTransition(doc: Y.Doc, slide: string, kind: string | null) {
  const map = doc.getMap('slides');
  const text = map.get(slide);
  if (typeof text !== 'string') return;
  const { transition, ...rest } = JSON.parse(text) as { transition?: { kind: string } };
  const now = kind === null ? rest : { ...rest, transition: { ...transition, kind } };
  person(doc, () => map.set(slide, JSON.stringify(now)));
}

/** Write a whole slide, setting only the values that changed and dropping elements it lost. */
export function writeSlide(doc: Y.Doc, slide: Slide) {
  const set = (map: Y.Map<unknown>, key: string, value: unknown) => {
    const text = map.get(key);
    try {
      if (typeof text === 'string' && same(JSON.parse(text), value)) return;
    } catch {
      // Not JSON: write over it.
    }
    map.set(key, JSON.stringify(value));
  };
  const elements = doc.getMap('elements');
  person(doc, () => {
    set(doc.getMap('slides'), slide.id, { ...slide, elements: slide.elements.map((e) => e.id) });
    const keep = new Set(slide.elements.map((e) => `${slide.id}/${e.id}`));
    for (const e of slide.elements) set(elements, `${slide.id}/${e.id}`, e);
    for (const key of [...elements.keys()]) {
      if (key.startsWith(`${slide.id}/`) && !keep.has(key)) elements.delete(key);
    }
  });
}

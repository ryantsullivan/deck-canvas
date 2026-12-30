// What the person adds to a slide: text, shapes, lines, tables, icons and pictures. A new element
// goes where there is room, or in the place of a placeholder that was waiting for it.
import type * as Y from 'yjs';
import { placeOf } from './arrange';
import { around, boxed, keepWithin, PAGE_W, parts, person, type Box } from './edit';
import type { Element } from './deck';
import { isHint, newId } from './slides';
import type { Point } from './snapping';

/** A new element without an id or a place. */
export type Made = { type: string; [field: string]: unknown };

export interface Size {
  w: number;
  h: number;
}

/** Where slides keep their content: inside the margins and under the title. */
const CONTENT: Box = { x: 0.6, y: 1.6, w: 12.133, h: 5.4 };
/** The page up to its margins, beside and under the content too. */
const MARGINS: Box = { x: 0.25, y: 0.25, w: 12.833, h: 7 };
/** The room left around a new element, and the step free places are looked for in, in inches. */
const GAP = 0.125;
const STEP = 0.25;

/** The shapes on offer, by the name slides use, each with a key of its own. */
export const SHAPES = [
  { shape: 'rect', title: 'Rectangle', keys: 'Alt-R' },
  { shape: 'roundRect', title: 'Rounded rectangle', keys: 'Alt-Shift-R' },
  { shape: 'ellipse', title: 'Ellipse', keys: 'Alt-O' },
  { shape: 'triangle', title: 'Triangle', keys: 'Alt-Shift-G' },
  { shape: 'diamond', title: 'Diamond', keys: 'Alt-Shift-K' },
  { shape: 'rightArrow', title: 'Block arrow', keys: 'Alt-Shift-B' },
  { shape: 'homePlate', title: 'Arrow tag', keys: 'Alt-Shift-P' },
  { shape: 'chevron', title: 'Chevron', keys: 'Alt-Shift-V' },
] as const;

/** Whether something new can take an element's place: a placeholder, unless it is the title. */
export function isGap(e: Element | undefined): boolean {
  return e?.type === 'placeholder' && e.zone !== 'title';
}

/** The least room a chart, a table or a picture is given a whole box of the layout for. */
const ROOMY: Size = { w: 2.5, h: 1.9 };

export const hasRoom = (box: Box) => box.w >= ROOMY.w && box.h >= ROOMY.h;

/** The largest empty box of the slide that has the room, for something put in with nothing picked. */
export function roomyGap(elements: Element[], places: Map<string, Box>): string | undefined {
  let best: { id: string; area: number } | undefined;
  for (const e of elements) {
    const at = e.zone !== 'title' && isHint(e) && places.get(e.id);
    if (!at || !hasRoom(at)) continue;
    const area = at.w * at.h;
    if (!best || area > best.area + 0.01) best = { id: e.id, area };
  }
  return best?.id;
}

/** What is drawn of an element that leaves much of its place free: its words, or parts of a diagram. */
export function drawnPieces(id: string, kinds: string): Box[] {
  const svg = document.querySelector('.dk-editor .dk-slide svg');
  if (!svg) return [];
  const page = svg.getBoundingClientRect();
  const inch = page.width / PAGE_W;
  return [...svg.querySelectorAll(`g[data-id="${CSS.escape(id)}"] :is(${kinds})`)].map((line) => {
    const r = line.getBoundingClientRect();
    return {
      x: (r.left - page.left) / inch,
      y: (r.top - page.top) / inch,
      w: r.width / inch,
      h: r.height / inch,
    };
  });
}

/** The place the words of a text take, which is often far less than its zone, as it is drawn. */
export const wordsPlace = (id: string): Box | undefined =>
  around(drawnPieces(id, 'text')) ?? undefined;

/** The places the parts of a diagram take; undefined when that is all of its place. */
export function partsPlaces(id: string, place: Box): Box[] | undefined {
  const all = drawnPieces(id, 'rect, circle, ellipse, polygon, polyline, line, path, image, text');
  // One drawn over nearly all of it, such as a frame, leaves nothing free.
  const whole = all.some((b) => b.w * b.h > 0.8 * place.w * place.h);
  return whole || all.length === 0 ? undefined : all;
}

/** The places lines take, in short pieces: the box around one that slants is mostly empty. */
export function linePieces(lines: Iterable<[number, number][]>): Box[] {
  return [...lines].flatMap((line) =>
    line.slice(1).flatMap(([x, y], i) => {
      const [x0, y0] = line[i]!;
      const many = Math.ceil(Math.hypot(x - x0, y - y0) / STEP) || 1;
      return Array.from({ length: many }, (_, n) => {
        const at = (t: number) => ({ x: x0 + (x - x0) * t, y: y0 + (y - y0) * t, w: 0, h: 0 });
        return around([at(n / many), at((n + 1) / many)])!;
      });
    }),
  );
}

/** The places a chart's columns, slices, lines and words take, with its title and source. */
export function chartMarks(id: string): Box[] {
  return [id, `${id}#exhibit`, `${id}#source`].flatMap((part) =>
    drawnPieces(part, 'rect, circle, ellipse, polygon, polyline, path, text, line[data-mark]'),
  );
}

const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** How much smaller something is made at most to find room for it. */
const SHRINK = [1, 0.85, 0.7, 0.55];

/** The largest free place for something that can be smaller and keep its shape, as `freeSpot` looks. */
export function freeRoom(size: Size, taken: Box[], written = taken, marks = written): Box {
  return (
    shrunk(size, taken) ??
    shrunk(size, written) ??
    shrunk(size, marks) ??
    freeSpot(size, taken, undefined, written)
  );
}

/**
 * The place for an icon. It has one color and no ground of its own, so on something of that color it
 * would not show: rather than there, it goes in the margin of the page.
 */
export function iconSpot(size: Size, taken: Box[], written: Box[], marks: Box[]): Box {
  return (
    clearSpot(size, taken) ??
    clearSpot(size, written) ??
    shrunk(size, marks) ??
    shrunk(size, marks, MARGINS) ??
    freeSpot(size, taken, undefined, written)
  );
}

/** The free place for the largest of the sizes that has one. */
function shrunk(size: Size, taken: Box[], area = CONTENT): Box | null {
  for (const by of SHRINK) {
    const box = clearSpot({ w: size.w * by, h: size.h * by }, taken, area);
    if (box) return box;
  }
  return null;
}

/**
 * The free place nearest the middle of the content area, or nearest `at`. When there is none, one
 * that is clear of `written` will do, which leaves out the empty boxes of the layout, and then one
 * clear of `marks`, which has the columns of a chart and not all of its place. When the slide is
 * full it goes over the largest things, clear of the smaller ones, or else in the middle, a little
 * aside from anything it would cover exactly.
 */
export function freeSpot(
  size: Size,
  taken: Box[],
  at?: Point,
  written = taken,
  marks = written,
): Box {
  const clear = at
    ? null
    : (clearSpot(size, taken) ?? clearSpot(size, written) ?? clearSpot(size, marks));
  if (clear) return clear;
  // Over the largest things, which lose least by it, before the smaller ones.
  const small = at ? [] : [...written].sort((a, b) => a.w * a.h - b.w * b.h);
  while (small.pop() && small.length > 0) {
    const spot = clearSpot(size, small);
    if (spot) return spot;
  }
  const { x, y, w, h } = CONTENT;
  const home = { x: x + (w - size.w) / 2, y: y + (h - size.h) / 2 };
  const inside = (b: Point): Box => keepWithin({ ...b, ...size });
  let box = inside(at ? { x: at.x - size.w / 2, y: at.y - size.h / 2 } : home);
  const covers = (b: Box) =>
    taken.some((t) => Math.abs(t.x - b.x) < 0.1 && Math.abs(t.y - b.y) < 0.1);
  for (let i = 0; i < 12 && covers(box); i++) box = inside({ x: box.x + STEP, y: box.y + STEP });
  return box;
}

/** The free place nearest the middle of an area of the page; null when there is none. */
function clearSpot(size: Size, taken: Box[], area = CONTENT): Box | null {
  const { x, y, w, h } = area;
  const home = { x: x + (w - size.w) / 2, y: y + (h - size.h) / 2 };
  let best: Box | null = null;
  const far = (b: Point) => Math.hypot(b.x - home.x, b.y - home.y);
  const clear = (b: Box) => {
    const room = { x: b.x - GAP, y: b.y - GAP, w: b.w + 2 * GAP, h: b.h + 2 * GAP };
    return !taken.some((t) => overlaps(room, t));
  };
  // In line with the middle first, so that one after another stand in a row or a column.
  const tries = [home];
  for (let ty = y; ty + size.h <= y + h + 1e-6; ty += STEP) tries.push({ x: home.x, y: ty });
  for (let tx = x; tx + size.w <= x + w + 1e-6; tx += STEP) tries.push({ x: tx, y: home.y });
  for (let ty = y; ty + size.h <= y + h + 1e-6; ty += STEP)
    for (let tx = x; tx + size.w <= x + w + 1e-6; tx += STEP) tries.push({ x: tx, y: ty });
  for (const t of tries) {
    const box = { ...t, ...size };
    if ((!best || far(box) < far(best)) && clear(box)) best = box;
  }
  return best;
}

/** The size a picture is put in at: as it is at 96 pixels to the inch, or smaller to fit. */
export function pictureSize(pixels: { width: number; height: number }): Size {
  const [w, h] = [pixels.width / 96, pixels.height / 96];
  const scale = Math.min(1, 5.5 / w, 4 / h);
  // Rounded down, so it is never a hair less sharp than a screen.
  const down = (n: number) => Math.floor(n * scale * 1e4) / 1e4;
  return { w: down(w), h: down(h) };
}

/** An empty table: a row of headings, and rows under it. */
export const NEW_TABLE: Made = {
  type: 'table',
  header: true,
  rows: [
    ['', '', ''],
    ['', '', ''],
    ['', '', ''],
    ['', '', ''],
  ],
};

/** A chart with a few numbers to write over. The check before sharing knows these (check.rs). */
export const NEW_CHART: Made = {
  type: 'chart',
  chart: 'column',
  labels: true,
  data: {
    rows: [
      ['Category', 'Series'],
      ['First', 3],
      ['Second', 5],
      ['Third', 8],
    ],
  },
};

/** A new chart of a kind, with the numbers that kind draws. The names stay, for the check. */
export function newChart(kind: string): Made {
  const more: Record<string, unknown[][]> = {
    scatter: [
      ['Across', 'Up'],
      [2, 3],
      [5, 8],
      [8, 5],
    ],
    bubble: [
      ['Across', 'Up', 'Size'],
      [2, 3, 4],
      [5, 8, 9],
      [8, 5, 6],
    ],
    combo: [
      ['Columns', 'Line'],
      [3, 6],
      [5, 7],
      [8, 10],
    ],
  };
  const parts = /^(stacked|percent)/.test(kind)
    ? [
        ['Series', 'Another'],
        [3, 2],
        [5, 3],
        [8, 4],
      ]
    : undefined;
  const numbers = more[kind] ?? parts;
  if (!numbers) return { ...NEW_CHART, chart: kind };
  const rows = ['Category', 'First', 'Second', 'Third'].map((name, i) => [name, ...numbers[i]!]);
  return { ...NEW_CHART, chart: kind, data: { rows } };
}

/** A line between two elements, or on its own when there are not two to join. */
export function newLine(join: string[], taken: Box[]): Made {
  if (join.length === 2) {
    return { type: 'connector', from: { element: join[0] }, to: { element: join[1] } };
  }
  const { x, y, w } = freeSpot({ w: 3, h: 0.25 }, taken);
  return { type: 'connector', from: { x, y }, to: { x: x + w, y }, arrow: 'none' };
}

/**
 * Put new elements on a slide in one step, and return their ids: each in its box, or, for `fills`,
 * as what a placeholder was waiting for. Nothing happens when the slide has gone.
 */
export function insertElements(
  doc: Y.Doc,
  slide: string,
  made: { element: Made; box?: Box; fills?: string }[],
): string[] {
  const elements = doc.getMap('elements');
  const ids: string[] = [];
  const text = doc.getMap('slides').get(slide);
  if (typeof text !== 'string') return ids;
  person(doc, () => {
    const meta = JSON.parse(text) as { elements: string[] };
    const read = (id: string) => {
      const value = elements.get(`${slide}/${id}`);
      return typeof value === 'string' ? (JSON.parse(value) as Element) : null;
    };
    const held = [...elements.entries()]
      .filter(([key]) => key.startsWith(`${slide}/`))
      .map(([, value]) => String(value));
    for (const { element, box, fills } of made) {
      const gap = fills ? read(fills) : null;
      if (gap?.type === 'placeholder') {
        // It keeps what a placeholder and anything else have in common, such as its name.
        const { text: _words, style: _look, ...rest } = gap;
        elements.set(`${slide}/${gap.id}`, JSON.stringify({ ...rest, ...element }));
        ids.push(gap.id);
        continue;
      }
      const taken = (id: string) =>
        meta.elements.includes(id) || held.some((value) => value.includes(`"${id}"`));
      const id = newId('e', taken);
      const e: Element = { id, ...element };
      elements.set(`${slide}/${id}`, JSON.stringify(box ? boxed(e, box) : e));
      meta.elements.push(id);
      ids.push(id);
    }
    doc.getMap('slides').set(slide, JSON.stringify(meta));
  });
  return ids;
}

/**
 * The boxes elements of a slide were given, straight from the document: some may not be drawn yet. Those
 * of `known` elements are left out.
 */
export function givenBoxes(doc: Y.Doc, slide: string, known: string[] = []): Box[] {
  const boxes: Box[] = [];
  for (const [key, value] of doc.getMap('elements').entries()) {
    if (!key.startsWith(`${slide}/`) || typeof value !== 'string') continue;
    for (const e of parts([JSON.parse(value) as Element])) {
      const at = placeOf(e);
      if (at && !known.includes(e.id)) boxes.push(at);
    }
  }
  return boxes;
}

/** The picture files of a paste or a drop. */
export function pictureFiles(data: DataTransfer | null): File[] {
  return [...(data?.files ?? [])].filter((f) => f.type.startsWith('image/'));
}

export interface Kept {
  src: string;
  width: number;
  height: number;
}

/** Keep a copy of a picture beside the deck; throws a sentence that says why it could not be. */
export async function keepPicture(deck: string, file: File): Promise<Kept> {
  const q = new URLSearchParams({ deck, name: file.name || 'picture' });
  const response = await fetch(`/api/deck/asset?${q}`, { method: 'POST', body: file });
  if (response.ok) return (await response.json()) as Kept;
  if (response.status === 413) throw new Error(`\`${file.name}\` is too large`);
  throw new Error((await response.text()) || `the canvas answered ${response.status}`);
}

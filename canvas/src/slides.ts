// What the person does to whole slides in the filmstrip: add, move, copy, skip and remove. The deck's
// order and skipped list live in its one JSON value; a slide's own values are kept beside it.
import type * as Y from 'yjs';
import { findElement, partOf, PERSON, person, setElements, withInner, writeSlide } from './edit';
import { rowsIn, setCells, textOfCell, type At, type TableNames } from './datagrid';
import { readSuggestions } from './review';
import { readDeck, type Deck, type Element, type Slide } from './deck';

const ALPHABET = '23456789abcdefghjkmnpqrstuvwxyz';

/** A short id nothing in `taken` uses, as the deck model makes them (`s-3k9x`). */
export function newId(prefix: string, taken: (id: string) => boolean): string {
  for (let length = 4; ; length++) {
    for (let i = 0; i < 16; i++) {
      const random = crypto.getRandomValues(new Uint8Array(length));
      const id = `${prefix}-${[...random].map((n) => ALPHABET[n % ALPHABET.length]).join('')}`;
      if (!taken(id)) return id;
    }
  }
}

function newSlideId(doc: Y.Doc, deck: Deck): string {
  const suggested = [...doc.getMap('suggestions').values()].map(String);
  return newId(
    's',
    (id) =>
      deck.slides.includes(id) ||
      doc.getMap('slides').has(id) ||
      suggested.some((text) => text.includes(`"${id}"`)),
  );
}

export function readDeckJson(doc: Y.Doc): Deck {
  return JSON.parse(doc.getMap('deck').get('json') as string) as Deck;
}

function writeOrder(doc: Y.Doc, change: (deck: Deck) => Partial<Deck>) {
  const deck = readDeckJson(doc);
  doc.getMap('deck').set('json', JSON.stringify({ ...deck, ...change(deck) }));
}

/** A slide went in at `i` or left it: slides still suggested after it move along. */
export function shiftSuggested(doc: Y.Doc, i: number, by: 1 | -1, except?: Set<string>) {
  const map = doc.getMap('suggestions');
  for (const s of readSuggestions(doc)) {
    if (except?.has(s.id)) continue;
    if (s.kind === 'slide' && !s.before && s.at !== undefined && s.at > i)
      map.set(s.id, JSON.stringify({ ...s, at: s.at + by }));
  }
}

/** Put a slide in the deck after `after` (at the start for null), and return its id. */
function insert(doc: Y.Doc, after: string | null, make: (id: string) => Slide, notes?: string) {
  let id = '';
  person(doc, () => {
    const deck = readDeckJson(doc);
    id = newSlideId(doc, deck);
    writeSlide(doc, make(id));
    if (notes) doc.getMap('notes').set(id, notes);
    const order = [...deck.slides];
    const at = after === null ? 0 : order.indexOf(after) + 1 || order.length;
    order.splice(at, 0, id);
    shiftSuggested(doc, at, 1);
    writeOrder(doc, () => ({ slides: order }));
  });
  return id;
}

const HINTS: Record<string, string> = {
  lede: 'Subtitle',
  band: 'Takeaway',
  rail: 'What it means',
  ask: 'What you ask for',
  next: 'What happens next',
  gates: 'Decisions and dates',
  quote: 'What they said',
  'y-axis': 'What grows upward',
  'x-axis': 'What grows to the right',
};
const ENDINGS: [RegExp, string][] = [
  [/(^|-)head$/, 'Heading'],
  [/(^|-)step$/, 'Step'],
  [/(^|-)number$/, 'Number'],
  [/(^|-)label$/, 'What it counts'],
  [/(^|-)(main|left|right|top|bottom)$/, 'Text, chart, table or picture'],
  [/(^|-)(first|second|third|fourth)$/, 'Text'],
];

/**
 * What an empty box of a layout says: what goes there, or else its zone's name in words. The deck
 * model (crates/deck-model/src/relayout.rs) says the same.
 */
export function hintFor(zone: string): string {
  const known = HINTS[zone] ?? ENDINGS.find(([end]) => end.test(zone))?.[1];
  return known ?? plainly(zone);
}

/** A zone's name as words. */
function plainly(zone: string): string {
  const words = zone.replaceAll('-', ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** All that an empty box can say: it used to be its zone's name, and later `Text`. */
function hintsFor(zone: string): string[] {
  const now = hintFor(zone);
  return [now, plainly(zone), ...(now.startsWith('Text') ? ['Text'] : [])];
}

/** Whether an element is an empty box of its layout, which nobody has written in. */
export const isHint = (e: Element): boolean =>
  e.type === 'placeholder' &&
  typeof e.zone === 'string' &&
  hintsFor(e.zone).includes(String(e.text));

/** The empty boxes of a slide that have a place in its layout, the title first. */
export function waitingBoxes(slide: Slide, zones: string[]): Element[] {
  const boxes = slide.elements.filter(
    (e) => isHint(e) && (e.box || zones.includes(String(e.zone))),
  );
  const title = boxes.filter((e) => e.zone === 'title');
  return [...title, ...boxes.filter((e) => e.zone !== 'title')];
}

/**
 * The element of the slide that holds `id`, with these words in it; null when it has left the slide.
 * `hint` is what the box asked for before anything was typed.
 */
export function withWords(slide: Slide, id: string, text: string, hint?: string): Element | null {
  const el = findElement(slide.elements, id);
  const top = partOf(slide, id);
  if (!el || !top) return null;
  // A bullet with nothing after it is no words.
  const words = text.replace(/^\s*-(?=\s|$)/gm, '').trim();
  let now: Element = { ...el, text };
  // Words in the place of a placeholder are what it was waiting for, and without any a place of the
  // layout waits again.
  if (el.type === 'placeholder') now = words ? { ...now, type: 'text' } : el;
  else if (el.type === 'text' && !words && hint !== undefined)
    now = { ...el, type: 'placeholder', text: hint };
  else if (el.type === 'text' && !words && typeof el.zone === 'string' && el === top)
    now = { ...el, type: 'placeholder', text: hintFor(el.zone) };
  return withInner(top, now);
}

/** The slide's element with other words in a cell of a table, which can be inside it. */
export function withCell(slide: Slide, id: string, cell: At, text: string): Element | null {
  const table = findElement(slide.elements, id);
  const top = partOf(slide, id);
  // The row or column may have gone meanwhile, and is not made again.
  if (table?.type !== 'table' || !top) return null;
  if (rowsIn(table)[cell.row]?.[cell.column] === undefined) return null;
  return withInner(top, setCells(table, cell, [[text]]));
}

/** Words typed on a slide while they could not be written. */
export interface Words {
  slide: string;
  element: string;
  /** The cell of a table they are in. */
  cell?: At;
  /** The rows and columns of that table when they were typed, to find the cell again. */
  names?: TableNames;
  text: string;
  /** What they were when the person began. */
  from: string;
}

/** The words of an element, or of a cell of it; a box that waits for some has none. */
export const saidIn = (e: Element | undefined, cell?: At): string => {
  if (cell) return e ? textOfCell(rowsIn(e)[cell.row]?.[cell.column]) : '';
  return typeof e?.text === 'string' && e.type !== 'placeholder' ? e.text : '';
};

/** The slide with the words held for it. */
export function holding(slide: Slide, held: Words[]): Slide {
  return held
    .filter((h) => h.slide === slide.id)
    .reduce((s, h) => {
      const now = h.cell ? withCell(s, h.element, h.cell, h.text) : withWords(s, h.element, h.text);
      return now ? { ...s, elements: s.elements.map((e) => withInner(e, now)) } : s;
    }, slide);
}

/** Add an empty slide: a title and a text, both still to write. */
export function addSlide(doc: Y.Doc, after: string | null): string {
  const element = (zone: string): Element => ({
    id: `e-${zone}`,
    zone,
    type: 'placeholder',
    text: hintFor(zone),
  });
  return insert(doc, after, (id) => ({
    id,
    layout: 'title-only',
    elements: [element('title'), element('main')],
  }));
}

/** Put a copied slide in the deck after `after`, with its notes. */
export function pasteSlide(doc: Y.Doc, after: string | null, slide: Slide, notes?: string): string {
  return insert(doc, after, (id) => ({ ...slide, id }), notes);
}

/** Put copied slides in the deck after `after`, one after another, and return their ids. */
export function pasteSlides(
  doc: Y.Doc,
  after: string | null,
  copies: { slide: Slide; notes?: string }[],
): string[] {
  const ids: string[] = [];
  person(doc, () => {
    for (const { slide, notes } of copies)
      ids.push(pasteSlide(doc, ids.at(-1) ?? after, slide, notes));
  });
  return ids;
}

/** Copy slides, with their notes, to just after the last of them. */
export function duplicateSlides(doc: Y.Doc, slides: Slide[]): string[] {
  const copies = slides.map((slide) => {
    const notes = doc.getMap('notes').get(slide.id);
    return { slide, notes: typeof notes === 'string' ? notes : undefined };
  });
  return pasteSlides(doc, slides.at(-1)?.id ?? null, copies);
}

/** Move slides, in the order they have, so that they come right after `after` (first for null). */
export function moveSlides(doc: Y.Doc, ids: string[], after: string | null) {
  // Any may have left the deck while the person was dragging.
  const now = readDeckJson(doc).slides;
  if (after !== null && !now.includes(after)) return;
  const moving = now.filter((s) => ids.includes(s));
  const order = now.filter((s) => !moving.includes(s));
  // After one that moves itself is after the slide before it.
  const at = after === null ? -1 : now.indexOf(after);
  order.splice(now.slice(0, at + 1).filter((s) => !moving.includes(s)).length, 0, ...moving);
  if (order.join() === now.join()) return;
  person(doc, () => writeOrder(doc, () => ({ slides: order })));
}

/** Where slides go to be one place up or down in the deck; undefined at either end of it. */
export function stepsFor(
  deck: string[],
  ids: string[],
): { up: string | null | undefined; down: string | undefined } {
  const others = deck.filter((s) => !ids.includes(s));
  if (others.length === deck.length) return { up: undefined, down: undefined };
  const before = (at: number) => deck.slice(0, at).filter((s) => !ids.includes(s)).length;
  const first = before(deck.findIndex((s) => ids.includes(s)));
  const last = before(deck.findLastIndex((s) => ids.includes(s)));
  return { up: first > 0 ? (others[first - 2] ?? null) : undefined, down: others[last] };
}

/**
 * Draw the deck with another brand pack, or record the version of its own that is installed. Says
 * whether that changed the deck.
 */
export function setPack(doc: Y.Doc, pack: { name: string; version: string }) {
  const now = readDeckJson(doc).pack;
  if (now?.name === pack.name && now.version === pack.version) return false;
  person(doc, () => writeOrder(doc, (deck) => ({ pack: { ...deck.pack, ...pack } })));
  return true;
}

/** Leave slides out of presenting and export, or bring them back. */
export function skipSlides(doc: Y.Doc, ids: string[], skip: boolean) {
  person(doc, () =>
    writeOrder(doc, (deck) => {
      const rest = (deck.skipped ?? []).filter((s) => !ids.includes(s));
      return { skipped: skip ? [...rest, ...ids] : rest };
    }),
  );
}

/** Take slides out of the deck, with their elements and notes. */
export function removeSlides(doc: Y.Doc, ids: string[]) {
  person(doc, () => {
    for (const id of ids) {
      const at = readDeckJson(doc).slides.indexOf(id);
      if (at >= 0) shiftSuggested(doc, at, -1);
      writeOrder(doc, (deck) => ({
        slides: deck.slides.filter((s) => s !== id),
        skipped: (deck.skipped ?? []).filter((s) => s !== id),
      }));
      doc.getMap('slides').delete(id);
      doc.getMap('notes').delete(id);
      const elements = doc.getMap('elements');
      for (const key of [...elements.keys()]) if (key.startsWith(`${id}/`)) elements.delete(key);
    }
  });
}

/** The layout with no places of its own: rows, columns and grids fill the page. */
export const FREE = 'page';

type Titled = Element & { text?: string; children?: Element[] };

/** The element that holds a slide's title, inside groups too, as the deck model finds it. */
function titleIn(elements: Element[]): Titled | undefined {
  for (const e of elements as Titled[]) {
    if ((e.zone === 'title' || e.tag === 'h1') && typeof e.text === 'string') return e;
    const inside = Array.isArray(e.children) ? titleIn(e.children) : undefined;
    if (inside) return inside;
  }
  return undefined;
}

/** Whether a slide has a place for its title, written in or not. */
export const hasTitle = (slide: Slide) => !!titleIn(slide.elements);

/** A slide's action title in the light markup; empty while it is still to write. */
export function titleOf(slide: Slide): string {
  const e = titleIn(slide.elements);
  return e && e.type !== 'placeholder' ? e.text! : '';
}

/** Give a slide a new title, in the element that holds it or a new one. */
export function setTitle(doc: Y.Doc, id: string, text: string, tag?: string) {
  // The slide as it is now; it may have left the deck while the person was typing.
  const slide = readDeck(doc).slides.find((s) => s.id === id);
  if (!slide) return;
  const old = titleIn(slide.elements);
  if (!old) {
    const own = newId('e', (id) => JSON.stringify(slide.elements).includes(`"${id}"`));
    const e: Element =
      slide.layout === FREE
        ? { id: own, tag: 'h1', type: 'text', text }
        : { id: own, zone: 'title', type: 'text', text };
    // The blank layout has no place for a title.
    const layout = slide.layout === 'blank' ? 'title-only' : slide.layout;
    person(doc, () => writeSlide(doc, { ...slide, layout, elements: [e, ...slide.elements] }), tag);
    return;
  }
  // Words in the place of a placeholder are what it was waiting for, and without any it waits again.
  const plain = old.zone === 'title' && ['text', 'placeholder'].includes(old.type);
  const now = !plain
    ? { ...old, text }
    : { ...old, type: text ? 'text' : 'placeholder', text: text || 'Title' };
  const within = (e: Titled): Titled =>
    e === old ? now : Array.isArray(e.children) ? { ...e, children: e.children.map(within) } : e;
  const top = slide.elements.find((e) => titleIn([e]) === old)!;
  setElements(doc, slide.id, [within(top)], tag);
}

/** Set the deck's governing thought; an empty text removes it. */
export function setThought(doc: Y.Doc, text: string, tag?: string) {
  person(doc, () => writeOrder(doc, () => ({ thought: text || undefined })), tag);
}

/** How Claude's changes land in this deck. */
export function setMode(doc: Y.Doc, mode: NonNullable<Deck['mode']>) {
  doc.transact(() => writeOrder(doc, () => ({ mode })), PERSON);
}

/** Where the deck stands. It is no change to the slides, so an approved deck stays approved. */
export function setReview(doc: Y.Doc, review: NonNullable<Deck['review']>) {
  doc.transact(() => writeOrder(doc, () => ({ review })), PERSON);
}

export function renameDeck(doc: Y.Doc, title: string) {
  person(doc, () => writeOrder(doc, () => ({ title })));
}

// The deck as the page reads it from the live document: root maps of JSON strings (see
// crates/deck-canvas/src/live.rs). Values the page cannot read are skipped, never thrown on.
import type * as Y from 'yjs';

export interface Element {
  id: string;
  type: string;
  zone?: string;
  [field: string]: unknown;
}

export interface Slide {
  id: string;
  layout: string;
  elements: Element[];
  [field: string]: unknown;
}

export interface Deck {
  title: string;
  /** The brand pack the deck is drawn with. */
  pack?: { name: string; version?: string };
  /** The governing thought: the one sentence the deck argues. */
  thought?: string;
  slides: string[];
  skipped?: string[];
  mode?: 'auto' | 'suggest' | 'direct';
  review?: 'draft' | 'inReview' | 'approved';
  [field: string]: unknown;
}

export interface DeckView {
  deck: Deck | null;
  /** Slides in deck order; a slide whose files cannot be read is left out. */
  slides: Slide[];
}

function parse<T>(text: unknown): T | null {
  if (typeof text !== 'string') return null;
  try {
    return JSON.parse(text) as T;
  } catch {
    return null;
  }
}

/** A slide's JSON as stored, to tell whether it changed since the last read. */
export type Seen = Map<string, { texts: unknown[]; slide: Slide }>;

/**
 * Read the deck and its slides, in order, from the document. Elements stored for a slide but
 * missing from its list (two writers raced on a move and an edit) are kept after the listed ones,
 * sorted, as the engine reads them. A slide whose stored JSON did not change since the read that
 * filled `seen` comes back as the same object, so it is not drawn again.
 */
export function readDeck(doc: Y.Doc, seen: Seen = new Map()): DeckView {
  const deck = parse<Deck>(doc.getMap('deck').get('json'));
  if (!deck) return { deck: null, slides: [] };
  const slides = doc.getMap('slides');
  const elements = doc.getMap('elements');
  // The elements of each slide, by the slide, in one walk over them all.
  const held = new Map<string, string[]>();
  for (const key of elements.keys()) {
    const cut = key.indexOf('/');
    const list = held.get(key.slice(0, cut));
    if (list) list.push(key.slice(cut + 1));
    else held.set(key.slice(0, cut), [key.slice(cut + 1)]);
  }
  const out: Slide[] = [];
  for (const id of deck.slides) {
    const metaText = slides.get(id);
    const own = held.get(id) ?? [];
    const before = seen.get(id);
    // What did not change since is the same string, so this costs next to nothing.
    const texts = [metaText, ...own, ...own.map((e) => elements.get(`${id}/${e}`))];
    if (before?.texts.length === texts.length && texts.every((t, i) => t === before.texts[i])) {
      out.push(before.slide);
      continue;
    }
    const meta = parse<{ id: string; layout: string; elements: string[] }>(metaText);
    if (!meta || !Array.isArray(meta.elements)) continue;
    const listed = new Set(meta.elements);
    const ids = [...meta.elements, ...own.filter((e) => !listed.has(e)).sort()];
    const list: Element[] = [];
    for (const e of ids.map((e) => parse<Element>(elements.get(`${id}/${e}`)))) {
      if (e) list.push(e);
    }
    const slide: Slide = { ...meta, id: meta.id, layout: meta.layout, elements: list };
    seen.set(id, { texts, slide });
    out.push(slide);
  }
  return { deck, slides: out };
}

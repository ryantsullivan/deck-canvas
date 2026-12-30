// Claude's open suggestions as the live document holds them: the `suggestions` map, one JSON string
// per suggestion in the shape of `suggestions.json` (see crates/deck-model/src/suggestions.rs).
// What each one changes, and what taking or leaving it does, is worked out by the deck model, so the
// page and Claude's resolve_suggestion tool always come to the same deck.
import type * as Y from 'yjs';
import type { Deck, Element, Slide } from './deck';
import { PERSON, findElement, person, same, writeSlide } from './edit';
import type { Model } from './model';
import { paragraphs } from './markup';
import { excerpts } from './words';

export interface Suggestion {
  id: string;
  author: { kind: string; name: string };
  createdAt: string;
  reason: string;
  batch?: string;
  kind: 'slide' | 'order';
  slide?: string;
  /** The slide before and after, or for `order` the slide ids. */
  before?: Slide | string[];
  after?: Slide | string[];
  at?: number;
  [field: string]: unknown;
}

export interface Change {
  key: string;
  what: 'added' | 'removed' | 'changed';
  reason: string;
  /** Why it can no longer go in: the deck changed since. */
  stale: string | null;
}

export interface Review {
  id: string;
  slide: string | null;
  changes: Change[];
  /** The slide with every change that can go in; none when the slide goes away. */
  after: Slide | null;
}

export interface Settled {
  deck: Deck;
  slides: Slide[];
  removed: string[];
  left: Suggestion[];
  finished: string[];
  skipped: { id: string; key: string; why: string }[];
}

/** The elements of a slide that are not as they were, by id. */
export function changedOn(was: Slide, now: Slide): Set<string> {
  const before = new Map(was.elements.map((e) => [e.id, e]));
  return new Set(now.elements.filter((e) => !same(before.get(e.id), e)).map((e) => e.id));
}

/** Every suggestion the page can read, oldest first. */
export function readSuggestions(doc: Y.Doc): Suggestion[] {
  const out: Suggestion[] = [];
  for (const [id, text] of doc.getMap('suggestions').entries()) {
    if (typeof text !== 'string') continue;
    try {
      const s = JSON.parse(text) as Suggestion | null;
      if (s && s.id === id && s.author && (s.kind === 'slide' || s.kind === 'order')) out.push(s);
    } catch {
      // Left for the engine, which keeps it as it is.
    }
  }
  return out.sort(
    (a, b) => String(a.createdAt).localeCompare(String(b.createdAt)) || a.id.localeCompare(b.id),
  );
}

/**
 * Take or leave the suggestions in `ids`, out of every open one: every change of each, or only
 * `key`. One transaction.
 */
export function settle(
  doc: Y.Doc,
  model: Model,
  deck: Deck,
  slides: Slide[],
  suggestions: Suggestion[],
  ids: string[],
  accept: boolean,
  key?: string,
): Settled {
  const taken = suggestions.filter((s) => ids.includes(s.id));
  const others = suggestions.filter((s) => !ids.includes(s.id));
  const out = model.settle(deck, slides, taken, accept, key, others);
  // Leaving a suggestion changes nothing on the slides, so an approved deck stays approved.
  const change = accept ? person : (d: Y.Doc, f: () => void) => d.transact(f, PERSON);
  change(doc, () => {
    for (const slide of out.slides) writeSlide(doc, slide);
    for (const id of out.removed) {
      doc.getMap('slides').delete(id);
      doc.getMap('notes').delete(id);
      const elements = doc.getMap('elements');
      for (const k of [...elements.keys()]) if (k.startsWith(`${id}/`)) elements.delete(k);
    }
    const { slides: order, skipped } = out.deck;
    if (!same(order, deck.slides) || !same(skipped ?? [], deck.skipped ?? [])) {
      doc.getMap('deck').set('json', JSON.stringify({ ...deck, slides: order, skipped }));
    }
    const map = doc.getMap('suggestions');
    for (const s of out.left) map.set(s.id, JSON.stringify(s));
    for (const id of out.finished) map.delete(id);
  });
  return out;
}

/** What each type of element is called. */
export const KINDS: Record<string, string> = {
  text: 'text',
  chart: 'chart',
  table: 'table',
  image: 'picture',
  shape: 'shape',
  diagram: 'drawing',
  group: 'group',
  box: 'box',
  embed: 'embedded block',
};

/** Text as it reads on the slide, without its marks. */
const plainText = (marked: string) =>
  paragraphs(marked)
    .map(({ bullet, runs }) => (bullet > 0 ? '• ' : '') + runs.map((r) => r.text).join(''))
    .join(' ');

/** The lines of a text and how deep each is, without what stands out in them. */
const linesOf = (marked: string) =>
  JSON.stringify(
    paragraphs(marked).map(({ bullet, runs }) => [bullet, runs.map((r) => r.text).join('')]),
  );

/** A change in words: the text it takes out and puts in, or a short line. */
export function inWords(
  s: Suggestion,
  change: Change,
  order: string[],
): { deleted?: string; inserted?: string; summary: string } {
  if (s.kind === 'order') {
    const n = (ids: unknown) =>
      (Array.isArray(ids) ? (ids as string[]) : [])
        .filter((id) => order.includes(id))
        .map((id) => order.indexOf(id) + 1)
        .join(', ');
    return { deleted: n(s.before), inserted: n(s.after), summary: 'reorder the slides' };
  }
  if (change.key === 'slide') {
    const add = change.what === 'added';
    const line = add ? 'Add this slide' : 'Remove this slide';
    return { [add ? 'inserted' : 'deleted']: line, summary: line.toLowerCase() };
  }
  const [kindOfKey, id] = change.key.split(':') as [string, string?];
  if (id === undefined || kindOfKey === 'arrange') {
    const line =
      {
        layout: 'layout',
        arrange: id === undefined ? 'order of the elements' : 'order in a box',
        content: 'arrangement of the slide',
      }[kindOfKey] ?? 'slide settings';
    const layout = (v: unknown) => (v as Slide | undefined)?.layout;
    if (change.key === 'layout') {
      return { deleted: layout(s.before), inserted: layout(s.after), summary: 'change the layout' };
    }
    return { inserted: `Change the ${line}`, summary: `change the ${line}` };
  }
  const find = (v: unknown): Element | undefined =>
    v ? findElement((v as Slide).elements ?? [], id) : undefined;
  const [b, a] = [find(s.before), find(s.after)];
  // An empty text put in or taken out has no words to show, so it is named like the other kinds.
  const text = (e: Element | undefined) => (typeof e?.text === 'string' ? e.text : undefined);
  const kind = KINDS[(a ?? b)?.type ?? ''] ?? 'element';
  if ((text(b) ?? '') !== (text(a) ?? '')) {
    const [was, now] = [plainText(text(b) ?? ''), plainText(text(a) ?? '')];
    if (was && was === now) {
      const alike = linesOf(text(b) ?? '') === linesOf(text(a) ?? '');
      const what = alike ? 'what stands out' : 'the lines';
      return { inserted: `Change ${what} in “${now}”`, summary: `change ${what}` };
    }
    const [deleted, inserted] = was && now ? excerpts(was, now) : [was, now];
    return { deleted, inserted, summary: `${change.what} text` };
  }
  if (change.what === 'removed') {
    return { deleted: `Remove the ${kind}`, summary: `remove the ${kind}` };
  }
  const verb = change.what === 'added' ? 'Add a' : 'Change the';
  return { inserted: `${verb} ${kind}`, summary: `${verb.toLowerCase()} ${kind}` };
}

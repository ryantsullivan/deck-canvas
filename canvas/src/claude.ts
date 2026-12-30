// Claude at work in the deck, as the engine shares it (crates/deck-canvas/src/activity.rs): what it
// is doing, on which slide and elements, and how many of its changes can be taken back.
import { THE_AI_FIRST } from '@canvas/design';
import type * as Y from 'yjs';
import type { Change } from './history';

export interface AtWork {
  /** One short line, such as "Editing slide 3". */
  status?: string;
  slide?: string | null;
  elements?: string[];
  /** The slides Claude last changed or suggests changing; `n` is new with each call. */
  changed?: { n: number; slides: string[]; suggested: string[] };
}

/** Claude's state among everyone's awareness states. */
export function claudeAtWork(states: Iterable<unknown>): AtWork | null {
  for (const state of states) {
    const s = state as ({ user?: { kind?: string } } & AtWork) | null;
    if (s?.user?.kind === 'claude') return s;
  }
  return null;
}

export interface Undoable {
  count: number;
  /** Which change is the last. */
  n: number | null;
}

export function readUndoable(doc: Y.Doc): Undoable {
  try {
    return JSON.parse(String(doc.getMap('claude').get('undo'))) as Undoable;
  } catch {
    return { count: 0, n: null };
  }
}

/** The last comment that Claude has read of each thread it was given, by the thread's id. */
export function readSeen(doc: Y.Doc): Map<string, string> {
  const at = 'seen/';
  const given = [...doc.getMap('claude').entries()].filter(([key]) => key.startsWith(at));
  return new Map(given.map(([key, comment]) => [key.slice(at.length), String(comment)]));
}

const ask = (body: object) =>
  fetch('/api/deck/undo-claude', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });

/** Take Claude's step `n` off the engine's list, once the page is through with it. */
export async function dropStep(deck: string, n: number): Promise<boolean> {
  return (await ask({ deck, n, done: true })).ok;
}

/** What Claude's last change changed, or null when it is not step `n` any more. */
export async function lastStep(deck: string, n: number): Promise<Change[] | null> {
  const response = await ask({ deck, n });
  if (!response.ok) return null;
  const { changes } = (await response.json()) as {
    changes: (Omit<Change, 'before' | 'after'> & Record<'before' | 'after', string | null>)[];
  };
  return changes.map((c) => ({
    ...c,
    before: c.before ?? undefined,
    after: c.after ?? undefined,
  }));
}

/** The slides a change touched, by id. */
export function slidesOf(changes: Change[]): string[] {
  const ids = changes
    .filter((c) => c.map === 'slides' || c.map === 'elements' || c.map === 'notes')
    .map((c) => c.key.split('/')[0]!);
  return [...new Set(ids)];
}

/** What to say when Claude changed some slides or suggests changing some, by their numbers. */
export function changedWords(changed: number[], suggested: number[]): string {
  const name = (numbers: number[]) => {
    const list = [...new Set(numbers)].sort((a, b) => a - b);
    if (list.length === 1) return `slide ${list[0]}`;
    if (list.length > 4) return `${list.length} slides`;
    return `slides ${list.slice(0, -1).join(', ')} and ${list.at(-1)}`;
  };
  const said = [
    changed.length > 0 && `${THE_AI_FIRST} changed ${name(changed)}.`,
    suggested.length > 0 && `${THE_AI_FIRST} suggests a change to ${name(suggested)}.`,
  ].filter(Boolean);
  return said.join(' ') || `${THE_AI_FIRST} changed the deck.`;
}

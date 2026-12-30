// Comment threads as the live document holds them (see crates/deck-canvas/src/live.rs): each
// thread's own fields under its id in `threads`, and each comment under `<thread>/<comment>` in
// `comments`, with its place in the thread as `n`. A reply and a resolve made at the same moment on
// two sides then both land. The engine saves threads to the deck's `comments.json` and hands the
// ones addressed to Claude to the session.
import { asksAi } from '@canvas/design';
import type * as Y from 'yjs';
import { PERSON } from './edit';

export interface Author {
  kind: 'person' | 'claude' | string;
  name: string;
}

export interface Comment {
  id: string;
  author: Author;
  body: string;
  createdAt: string;
  toClaude?: boolean;
  [field: string]: unknown;
}

/** A named part of a diagram: its id in the drawing module, and its name. */
export interface Part {
  id: string;
  name: string;
}

export interface Anchor {
  slide: string;
  element?: string;
  elements?: string[];
  quote?: string;
  /** The named part of a diagram it is on. */
  part?: Part;
  [field: string]: unknown;
}

export interface Thread {
  id: string;
  anchor: Anchor;
  status?: 'open' | 'resolved';
  comments: Comment[];
  [field: string]: unknown;
}

function parse(text: unknown): Record<string, unknown> | null {
  if (typeof text !== 'string') return null;
  try {
    const v = JSON.parse(text) as unknown;
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** A comment's value in the document, with its place. */
type Stored = Comment & { n?: number };

/** One thread with its comments: those in its own value first, then the rest by place. */
function assemble(head: Record<string, unknown>, stored: Stored[]): Thread | null {
  if (typeof head.id !== 'string' || !head.anchor || typeof head.anchor !== 'object') return null;
  const own = Array.isArray(head.comments) ? (head.comments as Comment[]) : [];
  const key = (c: Stored) => c.n ?? Number.MAX_SAFE_INTEGER;
  const sorted = [...stored].sort(
    (a, b) =>
      key(a) - key(b) ||
      String(a.createdAt).localeCompare(String(b.createdAt)) ||
      String(a.id).localeCompare(String(b.id)),
  );
  const comments = [...own];
  for (const { n: _n, ...c } of sorted) {
    const at = comments.findIndex((o) => o.id === c.id);
    if (at >= 0) comments[at] = c;
    else comments.push(c);
  }
  if (!comments.every((c) => c && typeof c.body === 'string' && c.author)) return null;
  return { ...(head as unknown as Thread), comments };
}

/** Every thread the page can read, oldest first. A thread it cannot read is skipped. */
export function readThreads(doc: Y.Doc): Thread[] {
  const byThread = new Map<string, Stored[]>();
  for (const [key, text] of doc.getMap('comments').entries()) {
    const c = parse(text) as Stored | null;
    const slash = key.indexOf('/');
    if (!c || slash < 0) continue;
    const thread = key.slice(0, slash);
    byThread.set(thread, [...(byThread.get(thread) ?? []), c]);
  }
  const out: Thread[] = [];
  for (const [id, text] of doc.getMap('threads').entries()) {
    const head = parse(text);
    const t = head && assemble(head, byThread.get(id) ?? []);
    if (t && t.id === id) out.push(t);
  }
  const started = (t: Thread) => t.comments[0]?.createdAt ?? '';
  return out.sort((a, b) => started(a).localeCompare(started(b)) || a.id.localeCompare(b.id));
}

const NAME_KEY = 'deck-canvas.name';

/** The person's name on their comments: the one they set in this browser, or "You". */
export function personName(): string {
  try {
    const name = localStorage.getItem(NAME_KEY)?.trim();
    if (name) return name.slice(0, 60);
  } catch {
    // Storage may be unavailable.
  }
  return 'You';
}

function id(prefix: string): string {
  const bytes = crypto.getRandomValues(new Uint8Array(6));
  return `${prefix}-${[...bytes].map((b) => b.toString(16).padStart(2, '0')).join('')}`;
}

/** Now in RFC 3339 to the second, UTC, as the engine writes it. */
function now(): string {
  return new Date().toISOString();
}

function comment(body: string, toClaude: boolean): Comment {
  const c: Comment = {
    id: id('c'),
    author: { kind: 'person', name: personName() },
    body,
    createdAt: now(),
  };
  if (toClaude) c.toClaude = true;
  return c;
}

/** Write a thread's own fields, leaving its comments where they are, inside its value included. */
function writeHead(doc: Y.Doc, thread: Thread) {
  const threads = doc.getMap('threads');
  const comments = parse(threads.get(thread.id))?.comments ?? [];
  threads.set(thread.id, JSON.stringify({ ...thread, comments }));
}

function writeComment(doc: Y.Doc, threadId: string, c: Comment, n: number) {
  doc.getMap('comments').set(`${threadId}/${c.id}`, JSON.stringify({ ...c, n }));
}

function find(doc: Y.Doc, threadId: string): Thread | null {
  return readThreads(doc).find((t) => t.id === threadId) ?? null;
}

/** Start a thread; `toClaude` sends it to Claude whatever it says. Returns its id. */
export function startThread(doc: Y.Doc, anchor: Anchor, body: string, toClaude: boolean): string {
  const first = comment(body, toClaude);
  const thread: Thread = { id: id('t'), anchor, status: 'open', comments: [first] };
  doc.transact(() => {
    writeHead(doc, thread);
    writeComment(doc, thread.id, first, 0);
  }, PERSON);
  return thread.id;
}

/** Add the person's reply. A reply reopens a resolved thread. */
export function addReply(doc: Y.Doc, threadId: string, body: string) {
  const t = find(doc, threadId);
  if (!t) return;
  doc.transact(() => {
    writeComment(doc, threadId, comment(body, false), t.comments.length);
    if (t.status === 'resolved') writeHead(doc, { ...t, status: 'open' });
  }, PERSON);
}

export function setStatus(doc: Y.Doc, threadId: string, status: 'open' | 'resolved') {
  const t = find(doc, threadId);
  if (t && (t.status ?? 'open') !== status) {
    doc.transact(() => {
      writeHead(doc, { ...t, status });
      // Opened again it is a new question, which Claude has yet to be given.
      if (status === 'resolved') doc.getMap('claude').delete(`seen/${threadId}`);
    }, PERSON);
  }
}

/** The thread waits on Claude, by the engine's rule (`Thread::needs_claude`). */
export function waitsOnClaude(t: Thread): boolean {
  if ((t.status ?? 'open') !== 'open') return false;
  const said = t.comments.filter((c) => c.body.trim());
  const last = said[said.length - 1];
  if (!last || last.author.kind === 'claude') return false;
  const asks = (c: Comment) => !!c.toClaude || asksAi(c.body);
  return asks(last) || (!!said[0] && asks(said[0])) || said.some((c) => c.author.kind === 'claude');
}

/** Claude has read the last word of a thread that waits on it, going by `read`. */
export function seenByClaude(t: Thread, read: Map<string, string>): boolean {
  const last = t.comments.filter((c) => c.body.trim()).at(-1);
  return !!last && read.get(t.id) === last.id;
}

/** "just now", "5 min ago", "3 h ago", or the date. */
export function ago(iso: string, at = Date.now()): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return '';
  const min = Math.floor((at - then) / 60000);
  if (min < 1) return 'just now';
  if (min < 60) return `${min} min ago`;
  if (min < 24 * 60) return `${Math.floor(min / 60)} h ago`;
  return new Date(then).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

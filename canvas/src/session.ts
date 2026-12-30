// One open deck: the page's Y.Doc and its WebSocket to the engine (`/ws?doc=deck:<path>`, the
// y-websocket protocol).
//
// When the connection drops, the page keeps showing the deck as it last saw it and connects again
// with a fresh Y.Doc. A restarted engine builds its document from disk with new client ids, so
// merging the page's old history into it could bring back values the disk has since replaced. So a
// document with anything of the engine's in it is never used for a second connection.
import * as Y from 'yjs';
import { WebsocketProvider } from 'y-websocket';
import type { ConnectionState } from '@canvas/design';
import { History } from './history';
import { readDeck, type DeckView, type Seen } from './deck';
import { readThreads, type Part, type Thread } from './threads';
import { readSuggestions, type Suggestion } from './review';
import { SaveWatch, type Saving } from './saving';
import { claudeAtWork, readSeen, readUndoable, type AtWork, type Undoable } from './claude';

function readNotes(doc: Y.Doc): Map<string, string> {
  const notes = [...doc.getMap('notes').entries()];
  return new Map(notes.filter((n): n is [string, string] => typeof n[1] === 'string'));
}

/** The longest wait before the page tries to connect again, in milliseconds. */
const MAX_WAIT = 4000;

/** Whether a document holds any change, even one that waits for others before it. */
function holdsAny(doc: Y.Doc): boolean {
  return Y.encodeStateAsUpdate(doc).length > Y.encodeStateAsUpdate(new Y.Doc()).length;
}

export interface SessionState {
  connection: ConnectionState;
  synced: boolean;
  /** Whether the deck on screen is on disk yet. */
  saving: Saving;
  view: DeckView;
  /** The speaker notes, by slide. */
  notes: Map<string, string>;
  threads: Thread[];
  suggestions: Suggestion[];
  /** Claude at work, while the engine says so. */
  claude: AtWork | null;
  /** Claude's changes that can be taken back. */
  undoable: Undoable;
  /** The last comment that Claude has read of each thread, by the thread's id. */
  read: Map<string, string>;
  canUndo: boolean;
  canRedo: boolean;
}

export class DeckSession {
  doc!: Y.Doc;
  private provider!: WebsocketProvider;
  private seen: Seen = new Map();
  private state: SessionState = {
    connection: 'connecting',
    synced: false,
    saving: 'saved',
    view: { deck: null, slides: [] },
    notes: new Map(),
    threads: [],
    suggestions: [],
    claude: null,
    undoable: { count: 0, n: null },
    read: new Map(),
    canUndo: false,
    canRedo: false,
  };
  /** The person's edits to undo; they outlive a reconnect. */
  readonly history = new History(
    () => this.set({ canUndo: this.history.canUndo, canRedo: this.history.canRedo }),
    async (drawings) => {
      const response = await fetch('/api/deck/drawing', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ deck: this.path, drawings }),
      });
      if (!response.ok) return null;
      return ((await response.json()) as { modules: string[] }).modules;
    },
    async (moved) => {
      await fetch('/api/deck/drawing', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ deck: this.path, moved }),
      });
    },
  );
  private listeners = new Set<() => void>();
  private closed = false;
  /** Connections in a row that broke before the whole deck came. */
  private broken = 0;
  private again: ReturnType<typeof setTimeout> | undefined;
  private saves: SaveWatch;
  private selection: {
    slide: string;
    elements: string[];
    quote?: string;
    part?: Part;
    at: number;
  } | null = null;

  constructor(readonly key: string) {
    this.saves = new SaveWatch(this.path, (saving) => this.set({ saving }));
    this.connect();
  }

  private connect() {
    const doc = new Y.Doc();
    const base = `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}`;
    // y-websocket builds `${server}/${room}?params`, so the room is the route.
    const provider = new WebsocketProvider(base, 'ws', doc, {
      params: { doc: this.key },
      maxBackoffTime: MAX_WAIT,
      disableBc: true,
    });
    this.doc = doc;
    this.history.attach(doc);
    this.provider = provider;
    provider.awareness.setLocalStateField('user', { name: 'You', kind: 'person' });
    // A new connection shares the selection the person still has.
    if (this.selection) provider.awareness.setLocalStateField('selection', this.selection);
    let synced = false;
    provider.awareness.on('change', () => {
      if (this.provider !== provider) return;
      const claude = claudeAtWork(provider.awareness.getStates().values());
      if (JSON.stringify(claude) !== JSON.stringify(this.state.claude)) this.set({ claude });
    });
    provider.on('status', ({ status }: { status: string }) => {
      if (this.provider !== provider) return;
      if (status === 'connected') {
        this.set({ connection: synced ? 'connected' : 'connecting' });
      } else if (synced || holdsAny(doc)) {
        // Lost after it heard something: show the last view and start again on a fresh document.
        this.saves.stop();
        if (synced) this.set({ connection: 'offline', saving: 'saved', claude: null });
        provider.destroy();
        doc.destroy();
        if (this.closed) return;
        if (synced) return this.connect();
        // An engine that keeps breaking off is asked less and less often.
        this.broken += 1;
        this.again = setTimeout(() => this.connect(), Math.min(100 * 2 ** this.broken, MAX_WAIT));
      }
    });
    provider.on('sync', (now: boolean) => {
      if (!now || this.provider !== provider) return;
      synced = true;
      this.broken = 0;
      this.set({
        connection: 'connected',
        synced: true,
        view: readDeck(doc, this.seen),
        notes: readNotes(doc),
        threads: readThreads(doc),
        suggestions: readSuggestions(doc),
        undoable: readUndoable(doc),
        read: readSeen(doc),
      });
      this.saves.met();
    });
    doc.on('update', () => {
      if (synced && this.provider === provider) {
        this.saves.changed();
        this.set({
          view: readDeck(doc, this.seen),
          notes: readNotes(doc),
          threads: readThreads(doc),
          suggestions: readSuggestions(doc),
          undoable: readUndoable(doc),
          read: readSeen(doc),
        });
      }
    });
  }

  /** Share what the person has selected, and any words or part picked in it, for Claude's get_selection. */
  setSelection(slide: string, elements: string[], quote?: string, part?: Part) {
    this.selection = { slide, elements, at: Date.now() };
    if (quote) this.selection.quote = quote;
    if (part) this.selection.part = part;
    this.provider.awareness.setLocalStateField('selection', this.selection);
  }

  /** The deck folder, from the document key (`deck:<path>`). */
  get path(): string {
    return this.key.replace(/^deck:/, '');
  }

  /** Wait until the document is as `ready` asks, or for two seconds. */
  until(ready: (doc: Y.Doc) => boolean): Promise<void> {
    return new Promise((done) => {
      const finish = () => {
        clearTimeout(late);
        stop();
        done();
      };
      const late = setTimeout(finish, 2000);
      const stop = this.subscribe(() => ready(this.doc) && finish());
      if (ready(this.doc)) finish();
    });
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };

  getState = (): SessionState => this.state;

  private set(patch: Partial<SessionState>) {
    this.state = { ...this.state, ...patch };
    for (const fn of this.listeners) fn();
  }

  destroy() {
    this.closed = true;
    clearTimeout(this.again);
    this.saves.stop();
    this.provider.destroy();
    this.doc.destroy();
  }
}

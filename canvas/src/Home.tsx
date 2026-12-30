// The page of all decks in the project. What it looks like and does is shared by every canvas; what it
// shows and what its actions do to a deck is here.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { FilesHome, THE_AI, type HomeFile } from '@canvas/design';
import { ago } from './threads';

/** A deck as `GET /api/deck/decks` lists it. */
interface Listed {
  path: string;
  title?: string;
  slides?: number;
  /** When it last changed, in milliseconds since 1970. */
  changed: number;
  /** Why it cannot be opened. */
  problem?: string;
  /** What to say to Claude, who can mend it. */
  ask?: string;
}

const addressOf = (path: string) => `?${new URLSearchParams({ deck: `deck:${path}` })}`;

function fileOf(deck: Listed): HomeFile {
  const { path, title = path, slides, changed, problem, ask } = deck;
  const cover = new URLSearchParams({ deck: path, v: String(changed) });
  return {
    path,
    title,
    about: `${slides} ${slides === 1 ? 'slide' : 'slides'}, changed ${ago(new Date(changed).toISOString())}`,
    href: addressOf(path),
    picture: `/api/deck/cover?${cover}`,
    problem,
    ask,
  };
}

/** Ask the canvas for something. It fails with why, or with `failed` where there is no answer. */
async function post<T>(what: string, body: object, failed: string): Promise<T> {
  let response: Response;
  try {
    response = await fetch(`/api/deck/${what}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
  } catch {
    throw new Error(`${failed}: the canvas has stopped. Ask ${THE_AI} to open it again.`);
  }
  if (!response.ok) throw new Error(await response.text());
  return (await response.json()) as T;
}

/** Make a deck and go to it. */
export async function newDeck(title: string) {
  const { path } = await post<{ path: string }>('new', { title }, 'No deck was made');
  location.assign(addressOf(path));
}

export function Home() {
  const [decks, setDecks] = useState<Listed[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** How many times the list was asked for. An answer that a later one overtook is out of date. */
  const asked = useRef(0);
  const read = useCallback(async () => {
    const mine = ++asked.current;
    try {
      const response = await fetch('/api/deck/decks', { cache: 'no-store' });
      if (!response.ok) throw new Error(await response.text());
      const list = (await response.json()) as Listed[];
      if (mine !== asked.current) return;
      setDecks(list);
      setProblem(null);
    } catch {
      if (mine !== asked.current) return;
      setProblem(
        `The decks could not be listed: the canvas has stopped. Ask ${THE_AI} to open it again.`,
      );
    }
  }, []);
  useEffect(() => {
    document.title = 'Decks';
    void read();
    const again = () => {
      if (document.visibilityState === 'visible') void read();
    };
    // An edit made just before coming here is on disk a moment later, and Claude may make or change
    // a deck at any time.
    const soon = setTimeout(again, 1500);
    const now = setInterval(again, 10_000);
    // The browser can bring this page back as it was left.
    const back = (e: PageTransitionEvent) => e.persisted && again();
    document.addEventListener('visibilitychange', again);
    window.addEventListener('pageshow', back);
    return () => {
      clearTimeout(soon);
      clearInterval(now);
      document.removeEventListener('visibilitychange', again);
      window.removeEventListener('pageshow', back);
    };
  }, [read]);

  const files = useMemo(() => decks?.map(fileOf) ?? null, [decks]);
  return (
    <FilesHome
      words={{ one: 'deck', many: 'decks' }}
      files={files}
      problem={problem}
      onNew={newDeck}
      onRename={async ({ path }, title) => {
        await post('rename', { deck: path, title }, 'The deck was not renamed');
        await read();
      }}
      onCopy={async ({ path, title }) => {
        const ask = { deck: path, title: `${title} copy` };
        const copy = await post<{ path: string }>('copy', ask, 'The deck was not copied');
        await read();
        return copy.path;
      }}
      onDelete={async ({ path }) => {
        const failed = 'The deck was not deleted';
        const { name } = await post<{ name: string }>('delete', { deck: path }, failed);
        await read();
        return async () => {
          await post('restore', { name }, 'The deck did not come back');
          await read();
        };
      }}
    />
  );
}

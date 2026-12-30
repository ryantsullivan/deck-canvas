// What a link shows when its deck cannot be opened: it is not there, or its files are damaged.
import { useEffect, useState } from 'react';
import { CopyForClaude, useAllFiles } from '@canvas/design';

/** What `GET /api/deck/there` says of a deck. */
export interface There {
  there: boolean;
  /** Why it cannot be opened, for the person. */
  problem?: string;
  /** What to say to Claude, who can mend it. */
  ask?: string;
}

/** How often the page looks again, in milliseconds. */
const AGAIN = 3000;

/** Whether a deck can be opened, or nothing without an answer. */
async function look(path: string): Promise<There | null> {
  try {
    const q = new URLSearchParams({ deck: path });
    const response = await fetch(`/api/deck/there?${q}`, { cache: 'no-store' });
    if (response.ok) return (await response.json()) as There;
  } catch {
    // The canvas has stopped.
  }
  return null;
}

/** What is known of the deck of a link, looked at again until it can be opened. */
export function useThere(path: string): There | null {
  const [there, setThere] = useState<There | null>(null);
  const opens = !!there?.there && !there.problem;
  useEffect(() => {
    if (opens) return;
    let live = true;
    const ask = async () => {
      const now = await look(path);
      // With no answer to the first, the deck is tried, and the page says how that goes.
      if (live) setThere((was) => now ?? was ?? { there: true });
    };
    void ask();
    const again = setInterval(() => document.visibilityState === 'visible' && void ask(), AGAIN);
    return () => {
      live = false;
      clearInterval(again);
    };
  }, [path, opens]);
  return there;
}

export function Unopened({ path, problem, ask }: { path: string; problem?: string; ask?: string }) {
  const title = problem ? 'This deck cannot be opened' : 'This deck is not here';
  const allFiles = useAllFiles();
  useEffect(() => {
    document.title = title;
  }, [title]);
  return (
    <main className="dk-unopened">
      <h1>{title}.</h1>
      <p>{problem ?? 'It may have been renamed, moved or deleted.'}</p>
      <p className="dc-file-path">{path}</p>
      {ask && (
        <div>
          <CopyForClaude text={ask} word="deck" />
        </div>
      )}
      <a className="dc-button dc-button-primary dc-button-md" href={allFiles}>
        All files
      </a>
    </main>
  );
}

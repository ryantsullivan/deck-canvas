// What the page says aloud about Claude's work, and taking back Claude's last change.
import { useEffect, useRef } from 'react';
import { changedWords, dropStep, lastStep, readUndoable, slidesOf, type AtWork } from './claude';
import type { DeckSession } from './session';
import { MAPS, type Turned } from './history';

/** Quiet time after a change before it is said, so a run of them is said once. */
const QUIET_MS = 1200;
/** The least time between two announcements. */
const GAP_MS = 6000;

/** Tell people who use a screen reader which slides Claude changed. */
export function useClaudeAloud(
  claude: AtWork | null,
  slides: string[],
  say: (words: string) => void,
) {
  const heard = useRef<number | null>(null);
  const waiting = useRef({ slides: [] as string[], suggested: [] as string[] });
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const last = useRef(0);
  const now = useRef({ slides, say });
  now.current = { slides, say };
  const changed = claude?.changed;
  useEffect(() => {
    if (!changed || changed.n === heard.current) return;
    heard.current = changed.n;
    waiting.current.slides.push(...changed.slides);
    waiting.current.suggested.push(...changed.suggested);
    clearTimeout(timer.current);
    const wait = Math.max(QUIET_MS, last.current + GAP_MS - Date.now());
    timer.current = setTimeout(() => {
      last.current = Date.now();
      const numbers = (ids: string[]) =>
        ids.map((id) => now.current.slides.indexOf(id) + 1).filter((n) => n > 0);
      const { slides, suggested } = waiting.current;
      waiting.current = { slides: [], suggested: [] };
      now.current.say(changedWords(numbers(slides), numbers(suggested)));
    }, wait);
  }, [changed]);
  useEffect(() => () => clearTimeout(timer.current), []);
}

/**
 * Take back Claude's last change: how much of it went, the slides it had touched, and whether it is
 * over with, so that the one before it is next.
 */
export async function undoClaude(
  session: DeckSession,
  asked: number,
): Promise<{ done: Turned; slides: string[]; over: boolean; n: number }> {
  let n = asked;
  const { doc } = session;
  /** What the page showed as the person asked. */
  const seen = new Map(
    MAPS.map((map) => [map as string, new Map(doc.getMap(map).entries())] as const),
  );
  let changes;
  try {
    changes = await lastStep(session.path, n);
    if (!changes) {
      // The number of a change comes just after the change itself, so the person can have seen a
      // newer one than the page could name.
      await session.until((now) => readUndoable(now).n !== n);
      const newer = readUndoable(session.doc).n;
      if (newer !== null && newer > n) {
        const last = await lastStep(session.path, newer);
        // One that came after they asked is not what they asked to take back.
        if (last?.every((c) => seen.get(c.map)?.get(c.key) === c.after)) {
          n = newer;
          changes = last;
        }
      }
    }
  } catch {
    return { done: 'failed', slides: [], over: false, n };
  }
  // The connection dropped meanwhile, and the new document is still empty.
  if (session.doc !== doc) return { done: 'failed', slides: [], over: false, n };
  if (!changes) return { done: 'refused', slides: [], over: false, n };
  const done = await session.history.takeBack(changes);
  // One that failed can be tried again.
  const over = done !== 'failed' && (await dropStep(session.path, n).catch(() => false));
  return { done, slides: slidesOf(changes), over, n };
}

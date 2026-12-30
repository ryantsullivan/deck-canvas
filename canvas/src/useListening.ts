import { useEffect, useState } from 'react';

const ASK_MS = 5000;
/** How often while nothing waits for Claude, when only the top bar shows it. */
const CALM_MS = 30_000;

/**
 * Whether Claude hears of a comment by itself now, asked of the engine more often while one waits. Null
 * until the engine has said.
 */
export function useListening(deck: string, waiting: boolean): boolean | null {
  const [listening, setListening] = useState<boolean | null>(null);
  useEffect(() => {
    let done = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      try {
        const q = new URLSearchParams({ deck });
        const response = await fetch(`/api/deck/listening?${q}`, { cache: 'no-store' });
        const answer = response.ok && ((await response.json()) as { listening: boolean });
        if (!done && answer) setListening(answer.listening);
      } catch {
        // The canvas has stopped, which the page says elsewhere.
      }
      if (!done) timer = setTimeout(() => void ask(), waiting ? ASK_MS : CALM_MS);
    };
    void ask();
    return () => {
      done = true;
      clearTimeout(timer);
    };
  }, [deck, waiting]);
  return listening;
}

// The slide that is open in this tab, so that loading the page again comes back to it.
import { takePlace } from '@canvas/design';

const key = (deck: string) => `deck-canvas open ${deck}`;

function lastOpen(deck: string): string | null {
  try {
    return sessionStorage.getItem(key(deck));
  } catch {
    return null;
  }
}

export function keepOpen(deck: string, slide: string) {
  try {
    sessionStorage.setItem(key(deck), slide);
  } catch {
    // The page opens on the first slide then.
  }
}

/** The slide to open first: the one that the link names, or else the one that was open. */
export function openAt(deck: string): string | null {
  const named = takePlace();
  if (named) keepOpen(deck, named);
  return named ?? lastOpen(deck);
}

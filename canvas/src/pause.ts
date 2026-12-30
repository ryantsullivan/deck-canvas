// Words are saved while they are typed: once the person pauses, without leaving the field, so that
// what the page says is saved is, and Claude reads what is there.
import { useEffect, useRef, useSyncExternalStore } from 'react';

/** How long after the last key the words are saved, in milliseconds. */
export const PAUSE_MS = 800;

let steps = 0;

/** A tag for all that is typed in a field until the person leaves it, which undoes as one step. */
export const typingStep = () => `held typing ${(steps += 1)}`;

/** Save what is `typed` after a pause; null is nothing to save. */
export function usePause(typed: unknown, save: () => void) {
  const latest = useRef(save);
  latest.current = save;
  useEffect(() => {
    if (typed === null) return;
    const timer = setTimeout(() => latest.current(), PAUSE_MS);
    return () => clearTimeout(timer);
  }, [typed]);
}

/** How many fields hold something that is not in the deck yet, and who wants to know. */
let unsaved = 0;
const told = new Set<() => void>();
const count = (by: number) => {
  unsaved += by;
  for (const tell of told) tell();
};

/** Say that a field holds something typed that is not in the deck yet. */
export function useUnsaved(holds: boolean) {
  useEffect(() => {
    if (!holds) return;
    count(1);
    return () => count(-1);
  }, [holds]);
}

/** The same for a field that keeps its words outside of React: call it with what it holds now. */
export function useHolding(): (holds: boolean) => void {
  const held = useRef(false);
  const hold = useRef((holds: boolean) => {
    if (held.current === holds) return;
    held.current = holds;
    count(holds ? 1 : -1);
  });
  useEffect(() => () => hold.current(false), []);
  return hold.current;
}

/** Whether any field does, so that the page does not say it is saved. */
export const useAnyUnsaved = () =>
  useSyncExternalStore(
    (tell) => {
      told.add(tell);
      return () => told.delete(tell);
    },
    () => unsaved > 0,
  );

/** Save as the field goes away, which it can before it loses focus, as when another slide opens. */
export function useLastSave(save: () => void) {
  const latest = useRef(save);
  latest.current = save;
  useEffect(() => () => latest.current(), []);
}

// When the small pictures of slides are drawn: those in view first, a few in each frame, and the others
// one at a time while the page has nothing else to do, so that a long deck opens as fast as a short one.
import { useEffect, useState, type RefObject } from 'react';

/** How many are drawn in one frame. */
const EACH = 2;

type Turn = () => void;
const waiting = new Map<Element, Turn>();
/** Those that can be seen now. One that is scrolled past before its turn waits again. */
const seen = new Set<Element>();
/** The last one that came into view. */
let last: Element | null = null;
let framed = false;
let idle = false;

const later: (run: () => void) => void =
  typeof requestIdleCallback === 'function'
    ? (run) => requestIdleCallback(run)
    : (run) => setTimeout(run, 30);

/** Run something soon, once what the person waits for is on the screen. */
export const soon: (run: () => void) => () => void =
  typeof requestIdleCallback === 'function'
    ? (run) => {
        const id = requestIdleCallback(run, { timeout: 150 });
        return () => cancelIdleCallback(id);
      }
    : (run) => {
        const id = setTimeout(run, 60);
        return () => clearTimeout(id);
      };

function take(el: Element) {
  const turn = waiting.get(el);
  waiting.delete(el);
  seen.delete(el);
  watch?.unobserve(el);
  turn?.();
}

function frame() {
  framed = false;
  for (const el of [...seen].slice(0, EACH)) take(el);
  if (seen.size > 0) askFrame();
}

function askFrame() {
  if (framed) return;
  framed = true;
  requestAnimationFrame(frame);
}

function askIdle() {
  if (idle || waiting.size === 0) return;
  idle = true;
  later(() => {
    idle = false;
    if (seen.size === 0) {
      // The one after what was looked at last, where the person is most likely to go.
      const all = [...waiting.keys()];
      const ahead = all.find((el) => last && last.compareDocumentPosition(el) & 4);
      const next = ahead ?? all[0];
      if (next) take(next);
    }
    askIdle();
  });
}

const watch =
  typeof IntersectionObserver === 'function'
    ? new IntersectionObserver((all) => {
        for (const { target, isIntersecting } of all) {
          if (isIntersecting) last = target;
          if (isIntersecting && waiting.has(target)) seen.add(target);
          else seen.delete(target);
        }
        if (seen.size > 0) askFrame();
      })
    : null;

/** Whether it is this element's turn to be drawn. Once it is, it stays so. */
export function useTurn(at: RefObject<Element | null>): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    const el = at.current;
    if (on || !el) return;
    waiting.set(el, () => setOn(true));
    watch?.observe(el);
    askIdle();
    return () => {
      waiting.delete(el);
      seen.delete(el);
      watch?.unobserve(el);
    };
  }, [at, on]);
  return on;
}

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { Button, IconButton } from '@canvas/design';
import { Minus, Plus } from '@canvas/design/icons';

/** The width of a slide at 100%, in pixels. */
export const FULL = 1280;

const STEPS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];
const LEAST = STEPS[0]!;
const MOST = STEPS.at(-1)!;

/** The next step from a scale, which may lie between two of them. */
export function stepFrom(scale: number, by: 1 | -1): number {
  const past = (s: number) => (by > 0 ? s > scale + 0.005 : s < scale - 0.005);
  return (by > 0 ? STEPS.find(past) : STEPS.findLast(past)) ?? (by > 0 ? MOST : LEAST);
}

export interface Zoom {
  /** The scale the person chose, or null while the slide fits the stage. */
  chosen: number | null;
  /** The scale the slide is shown at. */
  scale: number;
  fit: () => void;
  to: (scale: number) => void;
  step: (by: 1 | -1) => void;
}

/**
 * How large the slide is on the stage. It fits until the person zooms, by a key, the status bar, or
 * Control and the wheel (a pinch on a touchpad), which keeps the place under the pointer still.
 */
export function useZoom(stage: RefObject<HTMLElement | null>): Zoom {
  const [chosen, setChosen] = useState<number | null>(null);
  const [scale, setScale] = useState(1);
  /** The place to keep still through the next change: where it is on the slide and on screen. */
  const still = useRef<{ x: number; y: number; at: { x: number; y: number } } | null>(null);
  const slide = useCallback(
    () => stage.current?.querySelector<HTMLElement>('.dk-editor, .dk-suggested .dk-slide') ?? null,
    [stage],
  );

  const to = useCallback(
    (next: number, at?: { x: number; y: number }) => {
      const page = slide()?.getBoundingClientRect();
      const view = stage.current?.getBoundingClientRect();
      if (page && view) {
        const p = at ?? { x: view.left + view.width / 2, y: view.top + view.height / 2 };
        still.current = {
          x: (p.x - page.left) / page.width,
          y: (p.y - page.top) / page.height,
          at: p,
        };
      }
      setChosen(Math.min(MOST, Math.max(LEAST, next)));
    },
    [slide, stage],
  );

  useLayoutEffect(() => {
    const page = slide()?.getBoundingClientRect();
    const keep = still.current;
    still.current = null;
    if (!page || !keep || !stage.current) return;
    stage.current.scrollLeft += page.left + keep.x * page.width - keep.at.x;
    stage.current.scrollTop += page.top + keep.y * page.height - keep.at.y;
  }, [chosen, slide, stage]);

  useEffect(() => {
    const el = stage.current;
    if (!el) return;
    const measure = () => {
      const width = slide()?.clientWidth;
      if (width) setScale(width / FULL);
    };
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    // The slide's own box changes when the zoom does, and when another view takes its place.
    const swap = new MutationObserver(() => {
      watch.disconnect();
      watch.observe(el);
      const page = slide();
      if (page) watch.observe(page);
    });
    swap.observe(el, { childList: true });
    const page = slide();
    if (page) watch.observe(page);
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const width = slide()?.clientWidth;
      if (width) to((width / FULL) * Math.exp(-e.deltaY / 200), { x: e.clientX, y: e.clientY });
    };
    const touch = pinching(el, slide, to);
    // React's own wheel handlers cannot stop the browser zooming the page.
    el.addEventListener('wheel', wheel, { passive: false });
    return () => {
      watch.disconnect();
      swap.disconnect();
      el.removeEventListener('wheel', wheel);
      touch();
    };
  }, [slide, stage, to]);

  return {
    chosen,
    scale,
    fit: () => {
      still.current = null;
      setChosen(null);
    },
    to,
    // Measured now, since `scale` follows a moment after the slide changes size.
    step: (by) => to(stepFrom((slide()?.clientWidth ?? 0) / FULL || scale, by)),
  };
}

/** How far two fingers go apart or together before they zoom, in pixels; before that they only move. */
const SPREAD = 12;

/**
 * Two fingers on the slide zoom it and move the view, and what the first one had begun is given up.
 * Returns how to stop listening.
 */
function pinching(
  el: HTMLElement,
  slide: () => HTMLElement | null,
  to: (scale: number, at: { x: number; y: number }) => void,
): () => void {
  const fingers = new Map<number, { x: number; y: number }>();
  let pinch: { x: number; y: number; apart: number; from: number; zooms: boolean } | null = null;
  let due = 0;
  const between = () => {
    const [a, b] = [...fingers.values()] as [{ x: number; y: number }, { x: number; y: number }];
    return {
      x: (a.x + b.x) / 2,
      y: (a.y + b.y) / 2,
      apart: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)),
    };
  };
  const down = (e: PointerEvent) => {
    if (e.pointerType !== 'touch') return;
    // The first finger of a new touch: whatever was left of an earlier one is over.
    if (e.isPrimary) {
      fingers.clear();
      pinch = null;
      cancelAnimationFrame(due);
      due = 0;
    }
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (fingers.size < 2) return;
    // Only the first two count.
    e.stopPropagation();
    if (fingers.size > 2) return void fingers.delete(e.pointerId);
    const [first] = fingers.keys();
    const over = new PointerEvent('pointercancel', { bubbles: true, pointerId: first });
    (slide() ?? el).querySelector('.dk-overlay')?.dispatchEvent(over);
    const from = (slide()?.clientWidth ?? 0) / FULL;
    pinch = { ...between(), from, zooms: false };
  };
  /**
   * Once a frame, when both fingers have told where they are: they do so one after the other, and in
   * between a quick swipe looks as if they came together.
   */
  const measure = () => {
    cancelAnimationFrame(due);
    due = 0;
    if (!pinch || fingers.size < 2) return;
    const now = between();
    el.scrollBy(pinch.x - now.x, pinch.y - now.y);
    pinch.x = now.x;
    pinch.y = now.y;
    if (!pinch.zooms && Math.abs(now.apart - pinch.apart) > SPREAD) {
      pinch.zooms = true;
      pinch.apart = now.apart;
    }
    if (pinch.zooms && pinch.from) to((pinch.from * now.apart) / pinch.apart, now);
  };
  const move = (e: PointerEvent) => {
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (!pinch) return;
    e.stopPropagation();
    due ||= requestAnimationFrame(measure);
  };
  const up = (e: PointerEvent) => {
    if (!e.isTrusted || !fingers.has(e.pointerId)) return;
    if (due) measure();
    fingers.delete(e.pointerId);
    if (!pinch) return;
    // The finger that is left does nothing until it is lifted too.
    e.stopPropagation();
    if (fingers.size === 0) pinch = null;
  };
  const all = { pointerdown: down, pointermove: move, pointerup: up, pointercancel: up };
  const each = Object.entries(all) as [keyof typeof all, (e: PointerEvent) => void][];
  for (const [name, on] of each) el.addEventListener(name, on, true);
  return () => {
    cancelAnimationFrame(due);
    for (const [name, on] of each) el.removeEventListener(name, on, true);
  };
}

/** The zoom in the status bar. The scale in the middle goes back to fitting the slide. */
export function ZoomControl({ zoom }: { zoom: Zoom }) {
  const percent = `${Math.round(zoom.scale * 100)}%`;
  return (
    <div className="dk-zoom" role="group" aria-label="Zoom">
      <IconButton
        label="Zoom out"
        shortcut="Mod-Minus"
        size="sm"
        disabled={zoom.scale <= LEAST}
        onClick={() => zoom.step(-1)}
      >
        <Minus size={14} aria-hidden="true" />
      </IconButton>
      <Button size="sm" variant="ghost" onClick={zoom.fit}>
        {zoom.chosen === null ? `Fit, ${percent}` : percent}
      </Button>
      <IconButton
        label="Zoom in"
        shortcut="Mod-="
        size="sm"
        disabled={zoom.scale >= MOST}
        onClick={() => zoom.step(1)}
      >
        <Plus size={14} aria-hidden="true" />
      </IconButton>
    </div>
  );
}

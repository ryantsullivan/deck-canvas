// What the slides window and the presenter view draw alike.
import { memo, useEffect, useState, type RefObject } from 'react';
import type { Slide } from './deck';
import type { Link, Spot } from './link';
import { plain } from './markup';
import type { Model } from './model';
import { SlideView } from './SlideView';
import { titleOf } from './slides';
import type { Sources } from './sources';
import { waiting } from './talk';
import { useSaid } from './useSaid';

/** A slide drawn again only when it changes, so a step fades in on the drawing that is there. */
export const Drawn = memo(SlideView);

/** Rules that hide, inside `scope`, what has not appeared yet, whatever the drawing is replaced with. */
export function hidden(scope: string, slide: Slide, step: number): string {
  // A chart's title and source are drawn beside it, as `<id>#exhibit` and `<id>#source`.
  const ids = waiting(slide, step).flatMap((id) =>
    [`="${CSS.escape(id)}"`, `^="${CSS.escape(id)}#"`].map(
      (match) => `${scope} [data-slide="${CSS.escape(slide.id)}"] [data-id${match}]`,
    ),
  );
  return ids.length > 0 ? `${ids.join(',')}{opacity:0;transition:none}` : '';
}

/** Each slide's title as one plain line. */
export function useLines(model: Model, sources: Sources, slides: Slide[]): string[] {
  const titles = useSaid(model, sources, slides.map(titleOf));
  return titles.map((title) => plain(title).replaceAll('\n', ' '));
}

/** The pointer on the slide, moved in this window while `on`, or in the other. */
export function Pointer({
  link,
  on,
  frame,
}: {
  link: Link;
  on: boolean;
  /** The slide it points at. */
  frame: RefObject<HTMLElement | null>;
}) {
  const [at, setAt] = useState<Spot | null>(null);
  useEffect(() => link.listen((m) => m.type === 'pointer' && setAt(m.at)), [link]);
  useEffect(() => {
    if (!on) return;
    const show = (spot: Spot | null) => {
      setAt(spot);
      link.send({ type: 'pointer', at: spot });
    };
    const move = (e: PointerEvent) => {
      const r = frame.current!.getBoundingClientRect();
      const [x, y] = [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height];
      show(x >= 0 && x <= 1 && y >= 0 && y <= 1 ? { x, y } : null);
    };
    const leave = () => show(null);
    const page = document.documentElement;
    addEventListener('pointermove', move);
    page.addEventListener('pointerleave', leave);
    addEventListener('pagehide', leave);
    return () => {
      removeEventListener('pointermove', move);
      page.removeEventListener('pointerleave', leave);
      removeEventListener('pagehide', leave);
      show(null);
    };
  }, [link, on, frame]);
  if (!at) return null;
  return (
    <span
      className="dk-pointer"
      aria-hidden="true"
      style={{ left: `${at.x * 100}%`, top: `${at.y * 100}%` }}
    />
  );
}

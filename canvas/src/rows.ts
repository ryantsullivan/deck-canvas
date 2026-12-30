// Dropping a box between two others: where the rows, columns and grids of a slide have room between
// what they hold, and which of those places the pointer is at.
import type { Slide } from './deck';
import { isFlowing, movedTo, PAGE_H, PAGE_W, within, type Box } from './edit';
import type { Element } from './deck';
import type { Rendered } from './model';
import { FREE } from './slides';
import type { Point } from './snapping';

/** A place between two boxes. */
export interface Drop {
  /** The box it is in; null for the page itself. */
  into: string | null;
  /** What comes after it there; null at the end. */
  before: string | null;
  /** The line that shows it. */
  line: Box;
}

/** How far a line stands from the first and the last box, where there is no other beside it. */
const BESIDE = 0.06;

/** The places on a slide where a part of it can go between others. */
export function rowsOn(slide: Slide, drawn: Rendered, dragged: Element): Drop[] {
  if (slide.layout !== FREE) return [];
  const at = new Map(drawn.items.map((i) => [i.id, i]));
  const own = new Set(within([dragged]));
  const out: Drop[] = [];
  const look = (into: string | null, list: Element[], order: 'row' | 'column' | 'grid') => {
    const rest = list.filter((e) => e.id !== dragged.id);
    const next = (i: number) => rest[i + 1]?.id ?? null;
    const here = movedTo(dragged) || dragged.box ? -1 : list.findIndex((e) => e.id === dragged.id);
    const add = (before: string | null, line: Box) => {
      // Between its own neighbors it is already.
      if (here >= 0 && (list[here + 1]?.id ?? null) === before) return;
      out.push({ into, before, line });
    };
    const shown = rest.flatMap((e, i) => {
      const rect = isFlowing(e) && !movedTo(e) ? at.get(e.id)?.rect : undefined;
      return rect ? [{ rect, i }] : [];
    });
    const upright = (x: number, a: Box, b: Box): Box => {
      const y = Math.min(a.y, b.y);
      return { x, y, w: 0, h: Math.max(a.y + a.h, b.y + b.h) - y };
    };
    const level = (y: number, a: Box, b: Box): Box => {
      const x = Math.min(a.x, b.x);
      return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: 0 };
    };
    shown.forEach(({ rect: a, i }, n) => {
      const b = shown[n + 1]?.rect;
      const id = rest[i]!.id;
      if (order === 'column') {
        if (n === 0) add(id, level(a.y - BESIDE, a, a));
        if (!b) add(next(i), level(a.y + a.h + BESIDE, a, a));
        else if (b.y >= a.y + a.h - 0.01) add(next(i), level((a.y + a.h + b.y) / 2, a, b));
        return;
      }
      const before = shown[n - 1]?.rect;
      const follows = (one: Box | undefined, two: Box) =>
        !!one && two.x >= one.x + one.w - 0.01 && two.y < one.y + one.h && one.y < two.y + two.h;
      if (!follows(before, a)) add(id, upright(a.x - BESIDE, a, a));
      if (b && follows(a, b)) add(next(i), upright((a.x + a.w + b.x) / 2, a, b));
      else add(next(i), upright(a.x + a.w + BESIDE, a, a));
    });
  };
  const walk = (list: Element[]) => {
    for (const e of list) {
      const order = at.get(e.id)?.order;
      if (own.has(e.id) || e.type !== 'box' || !Array.isArray(e.children)) continue;
      const children = e.children as Element[];
      if (order) look(e.id, children, order);
      walk(children);
    }
  };
  look(null, slide.elements, 'column');
  walk(slide.elements);
  return out;
}

/** The place within `reach` of the pointer, the nearest and the innermost of those. */
export function dropAt(drops: Drop[], p: Point, reach: number): Drop | undefined {
  let best: { drop: Drop; away: number } | undefined;
  for (const drop of drops) {
    const { x, y, w, h } = drop.line;
    const along =
      p.x >= x - reach && p.x <= x + w + reach && p.y >= y - reach && p.y <= y + h + reach;
    const away = Math.abs(w === 0 ? p.x - x : p.y - y);
    if (along && away <= (best?.away ?? reach) + 1e-6) best = { drop, away };
  }
  const line = best?.drop.line;
  const onPage = line && line.x <= PAGE_W && line.y <= PAGE_H;
  return onPage ? best!.drop : undefined;
}

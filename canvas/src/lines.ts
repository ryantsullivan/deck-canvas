// The ends of a line: at an element, which it then follows, or at a place of their own.
import { aloud } from './aloud';
import type { Element, Slide } from './deck';
import { near, PAGE_H, PAGE_W, snap } from './edit';
import type { Point } from './snapping';

export type Side = 'from' | 'to';

type End = { element?: string; x?: number; y?: number } | undefined;

export const SIDES: Side[] = ['from', 'to'];
const other = (side: Side): Side => (side === 'from' ? 'to' : 'from');

/** The element an end of a line follows. */
export function followed(line: Element, side: Side): string | undefined {
  return (line[side] as End)?.element;
}

/** Whether an end can follow an element: not a line, nor what the other end follows. */
export function canJoin(line: Element, side: Side, to: Element): boolean {
  return to.type !== 'connector' && followed(line, other(side)) !== to.id;
}

/** The line with one end at an element, or at a point. */
export function ended(line: Element, side: Side, at: string | Point): Element {
  const end = typeof at === 'string' ? { element: at } : { x: near(at.x), y: near(at.y) };
  return { ...line, [side]: end };
}

/**
 * Where an end let go at `p` comes to rest: level with the other end when it is within `reach` of
 * it, and on the grid otherwise. Never off the page.
 */
export function restAt(p: Point, opposite: Point, reach: number, free: boolean): Point {
  const settle = (v: number, o: number, most: number) => {
    const at = free ? v : Math.abs(v - o) <= reach ? o : snap(v);
    return Math.min(Math.max(at, 0), most);
  };
  return { x: settle(p.x, opposite.x, PAGE_W), y: settle(p.y, opposite.y, PAGE_H) };
}

/** What an end of this line can be put at from a list, by id, each named as it is read aloud. */
export function joinable(slide: Slide, line: Element, side: Side): [string, string][] {
  const all = (list: Element[]): Element[] =>
    list.flatMap((e) => [e, ...(Array.isArray(e.children) ? all(e.children as Element[]) : [])]);
  return all(slide.elements)
    .filter((e) => canJoin(line, side, e))
    .map((e) => {
      const name = aloud(e, (text) => text);
      return [e.id, name.length > 40 ? `${name.slice(0, 39)}…` : name];
    });
}

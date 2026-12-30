// Where a drag settles: on the edges and centres of what is around it, at gaps equal to its
// neighbours', or else on the grid. Everything is in inches.
import { PAGE_H, PAGE_W, snap, type Box } from './edit';

export interface Point {
  x: number;
  y: number;
}

/** A line shown while dragging: what the dragged edge or centre lines up with, or an equal gap. */
export interface Guide {
  kind: 'line' | 'gap';
  /** The axis the guide holds a place on: `x` is an upright line, and a gap from left to right. */
  axis: 'x' | 'y';
  /** The place on that axis; for a gap, where it starts. */
  at: number;
  /** For a gap, how wide it is. */
  size: number;
  /** Where the line runs on the other axis; a gap is drawn at `from`. */
  from: number;
  to: number;
}

export interface Around {
  /** The other elements of the slide. */
  others: Box[];
  /** The zones of the slide's layout. */
  zones: Box[];
}

const SIZE = { x: 'w', y: 'h' } as const;
const CROSS = { x: 'y', y: 'x' } as const;
const PAGE: Box = { x: 0, y: 0, w: PAGE_W, h: PAGE_H };

const start = (b: Box, axis: 'x' | 'y') => b[axis];
const end = (b: Box, axis: 'x' | 'y') => b[axis] + b[SIZE[axis]];
const middle = (b: Box, axis: 'x' | 'y') => b[axis] + b[SIZE[axis]] / 2;
const close = (a: number, b: number) => Math.abs(a - b) < 1e-6;

/** The places a box can line up with on one axis, and the box each belongs to. */
function lines(around: Around, axis: 'x' | 'y') {
  const edges = [...around.others, ...around.zones].flatMap((b) => [
    { at: start(b, axis), of: b },
    { at: end(b, axis), of: b },
  ]);
  const centres = [...around.others, PAGE].map((b) => ({ at: middle(b, axis), of: b }));
  return { edges, centres };
}

/** The guides for the places of `box` that now match: one per place, along all it lines up with. */
function matches(
  box: Box,
  around: Around,
  axis: 'x' | 'y',
  places: { at: number; centre?: boolean }[],
): Guide[] {
  const { edges, centres } = lines(around, axis);
  const cross = CROSS[axis];
  return places.flatMap(({ at, centre }) => {
    const met = (centre ? centres : edges).filter((l) => close(l.at, at)).map((l) => l.of);
    if (met.length === 0) return [];
    const from = Math.min(...[box, ...met].map((b) => start(b, cross)));
    const to = Math.max(...[box, ...met].map((b) => end(b, cross)));
    return [{ kind: 'line' as const, axis, at, size: 0, from, to }];
  });
}

/** The smallest step in `steps` within `reach`; null when there is none. */
function nearest(steps: number[], reach: number): number | null {
  const near = steps.filter((d) => Math.abs(d) <= reach);
  return near.length > 0 ? near.reduce((a, b) => (Math.abs(b) < Math.abs(a) ? b : a)) : null;
}

/** The gaps between neighbours in the row (or column) `box` is in, and the ones beside it. */
function gaps(box: Box, others: Box[], axis: 'x' | 'y') {
  const cross = CROSS[axis];
  const row = others
    .filter((b) => start(b, cross) < end(box, cross) && end(b, cross) > start(box, cross))
    .sort((a, b) => start(a, axis) - start(b, axis));
  const before = row.filter((b) => middle(b, axis) < middle(box, axis)).at(-1);
  const after = row.find((b) => middle(b, axis) > middle(box, axis));
  const between = row.slice(1).flatMap((b, i) => {
    const size = start(b, axis) - end(row[i]!, axis);
    // The gap the box is dragged into is not one to match.
    return size > 0.01 && row[i] !== before ? [{ at: end(row[i]!, axis), size }] : [];
  });
  return { before, after, between };
}

function gapStep(box: Box, others: Box[], axis: 'x' | 'y', reach: number): number | null {
  const { before, after, between } = gaps(box, others, axis);
  const steps = between.flatMap(({ size }) => [
    ...(before ? [end(before, axis) + size - start(box, axis)] : []),
    ...(after ? [start(after, axis) - size - end(box, axis)] : []),
  ]);
  if (before && after) steps.push((end(before, axis) + start(after, axis)) / 2 - middle(box, axis));
  return nearest(steps, reach);
}

/** The equal gaps to show around a box that settled between its neighbours. */
function gapGuides(box: Box, others: Box[], axis: 'x' | 'y'): Guide[] {
  const { before, after, between } = gaps(box, others, axis);
  const own = [
    ...(before ? [{ at: end(before, axis), size: start(box, axis) - end(before, axis) }] : []),
    ...(after ? [{ at: end(box, axis), size: start(after, axis) - end(box, axis) }] : []),
  ].filter((g) => g.size > 0.01);
  const all = [...own, ...between];
  const shown = all.filter(
    (g) =>
      own.some((o) => close(o.size, g.size)) && all.some((o) => o !== g && close(o.size, g.size)),
  );
  const at = middle(box, CROSS[axis]);
  return shown.map((g) => ({ kind: 'gap', axis, ...g, from: at, to: at }));
}

/** How far a box dragged by `d` really goes, and the guides that say why. */
export function settleMove(
  box: Box,
  d: Point,
  around: Around,
  reach: number,
): { delta: Point; guides: Guide[] } {
  const now: Box = { ...box, x: box.x + d.x, y: box.y + d.y };
  const met = { x: false, y: false };
  const even = { x: false, y: false };
  for (const axis of ['x', 'y'] as const) {
    const { edges, centres } = lines(around, axis);
    const step = nearest(
      [
        ...edges.flatMap((l) => [l.at - start(now, axis), l.at - end(now, axis)]),
        ...centres.map((l) => l.at - middle(now, axis)),
      ],
      reach,
    );
    if (step !== null) {
      now[axis] += step;
      met[axis] = true;
    }
  }
  for (const axis of ['x', 'y'] as const) {
    if (met[axis]) continue;
    const step = gapStep(now, around.others, axis, reach);
    even[axis] = step !== null;
    now[axis] = step !== null ? now[axis] + step : snap(now[axis]);
  }
  const lined = (axis: 'x' | 'y') => {
    const sides = matches(now, around, axis, [{ at: start(now, axis) }, { at: end(now, axis) }]);
    // Between two sides that line up, the middle does too, and says nothing new.
    if (sides.length === 2) return sides;
    return [...sides, ...matches(now, around, axis, [{ at: middle(now, axis), centre: true }])];
  };
  const guides = (['x', 'y'] as const).flatMap((axis) => [
    ...(met[axis] ? lined(axis) : []),
    ...(met[axis] || even[axis] ? gapGuides(now, around.others, axis) : []),
  ]);
  return { delta: { x: now.x - box.x, y: now.y - box.y }, guides };
}

/** The same for a corner: the edges it moves settle, and otherwise the size stays on the grid. */
export function settleResize(
  box: Box,
  d: Point,
  corner: { left: boolean; top: boolean },
  around: Around,
  reach: number,
): { delta: Point; guides: Guide[] } {
  const delta = { ...d };
  const at = { x: 0, y: 0 };
  const met = { x: false, y: false };
  for (const axis of ['x', 'y'] as const) {
    const first = axis === 'x' ? corner.left : corner.top;
    const edge = first ? start(box, axis) : end(box, axis);
    const { edges } = lines(around, axis);
    const step = nearest(
      edges.map((l) => l.at - edge - d[axis]),
      reach,
    );
    met[axis] = step !== null;
    if (step !== null) delta[axis] += step;
    else {
      const size = box[SIZE[axis]];
      delta[axis] = first ? snap(edge + d[axis]) - edge : snap(size + d[axis]) - size;
    }
    at[axis] = edge + delta[axis];
  }
  const now: Box = {
    x: corner.left ? at.x : box.x,
    y: corner.top ? at.y : box.y,
    w: corner.left ? box.x + box.w - at.x : at.x - box.x,
    h: corner.top ? box.y + box.h - at.y : at.y - box.y,
  };
  const guides = (['x', 'y'] as const).flatMap((axis) =>
    met[axis] ? matches(now, around, axis, [{ at: at[axis] }]) : [],
  );
  return { delta, guides };
}

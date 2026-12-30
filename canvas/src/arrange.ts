// Arranging what the person selected on a slide: grouping, drawing order, lining up and spacing out.
// Grouping needs to know where everything is drawn, so the deck model does it.
import type * as Y from 'yjs';
import type { Element, Slide } from './deck';
import {
  findElement,
  isFlowing,
  keepNeighbours,
  movedTo,
  parts,
  person,
  placed,
  setElements,
  unmoved,
  wayTo,
  writeSlide,
  type Box,
} from './edit';
import type { Model } from './model';
import { newId } from './slides';

export type Side = 'left' | 'center' | 'right' | 'top' | 'middle' | 'bottom';

/** The page inside its margins, which one element on its own lines up with. */
const MARGINS: Box = { x: 0.6, y: 0.5, w: 12.133, h: 6.7 };

/** Group the selected elements, and return what to select. */
export function groupElements(doc: Y.Doc, model: Model, slide: Slide, ids: string[]): string[] {
  const id = newId('e', (id) => JSON.stringify(slide).includes(`"${id}"`));
  const after = model.group(slide, ids, id);
  if (!after.elements.some((e) => e.id === id)) return ids;
  person(doc, () => writeSlide(doc, after), undefined, true);
  return [id];
}

/** Take the selected groups apart, and return what to select: all they held, and the rest. */
export function ungroupElements(doc: Y.Doc, model: Model, slide: Slide, ids: string[]): string[] {
  const after = model.ungroup(slide, ids);
  if (after.freed.length === 0) return ids;
  person(doc, () => writeSlide(doc, after.slide), undefined, true);
  return after.slide.elements
    .map((e) => e.id)
    .filter((id) => ids.includes(id) || after.freed.includes(id));
}

/** One step on in the drawing order, or all the way. */
export type Step = 'forward' | 'backward' | 'front' | 'back';

/**
 * The drawing order with the picked elements one step on, or all the way. They keep their own
 * order, and pass one element that is not picked at a time.
 */
export function reordered(order: string[], picked: string[], to: Step): string[] {
  const is = (id: string) => picked.includes(id);
  if (to === 'front') return [...order.filter((id) => !is(id)), ...order.filter(is)];
  if (to === 'back') return [...order.filter(is), ...order.filter((id) => !is(id))];
  const out = to === 'forward' ? [...order].reverse() : [...order];
  // Read from the end they move towards, so those already there stay put.
  for (let i = 1; i < out.length; i++) {
    if (is(out[i]!) && !is(out[i - 1]!)) [out[i - 1], out[i]] = [out[i]!, out[i - 1]!];
  }
  return to === 'forward' ? out.reverse() : out;
}

/** The ids of what stands beside a part: in the box that holds it, or on the page. */
function beside(slide: Slide, id: string): string[] {
  const holder = wayTo(slide, id).at(-2);
  return ((holder?.children as Element[] | undefined) ?? slide.elements).map((e) => e.id);
}

/** What `reordered` would change: the picked elements that are not at that end yet. */
export function canReorder(slide: Slide, picked: string[], to: Step): boolean {
  return picked.some((id) => {
    const order = beside(slide, id);
    return reordered(order, picked, to).join() !== order.join();
  });
}

export function reorderElements(doc: Y.Doc, slide: Slide, picked: string[], to: Step) {
  const sorted = (list: Element[]): Element[] => {
    const inner = list.map((e) => {
      if (e.type !== 'box' || !Array.isArray(e.children)) return e;
      return { ...e, children: sorted(e.children as Element[]) };
    });
    const order = reordered(
      list.map((e) => e.id),
      picked,
      to,
    );
    return order.map((id) => inner.find((e) => e.id === id)!);
  };
  writeSlide(doc, { ...slide, elements: sorted(slide.elements) });
}

/** Whether the picked elements stand in rows and columns, where their order is their place. */
export const inFlow = (picked: Element[]): boolean =>
  picked.length > 0 && picked.every((e) => isFlowing(e) && !movedTo(e));

/** Boxes lined up on one side: with each other, or one on its own with the page. */
export function aligned(boxes: Map<string, Box>, side: Side): Map<string, Box> {
  const all = [...boxes.values()];
  const x = Math.min(...all.map((b) => b.x));
  const y = Math.min(...all.map((b) => b.y));
  const around =
    all.length > 1
      ? {
          x,
          y,
          w: Math.max(...all.map((b) => b.x + b.w)) - x,
          h: Math.max(...all.map((b) => b.y + b.h)) - y,
        }
      : MARGINS;
  const share = { left: 0, center: 0.5, right: 1, top: 0, middle: 0.5, bottom: 1 }[side];
  const across = side === 'left' || side === 'center' || side === 'right';
  return new Map(
    [...boxes].map(([id, b]) => [
      id,
      across
        ? { ...b, x: around.x + (around.w - b.w) * share }
        : { ...b, y: around.y + (around.h - b.h) * share },
    ]),
  );
}

/** Boxes with even gaps between the outer two, which stay. */
export function distributed(boxes: Map<string, Box>, along: 'x' | 'y'): Map<string, Box> {
  const size = along === 'x' ? 'w' : 'h';
  const list = [...boxes].sort(([, a], [, b]) => a[along] + a[size] / 2 - b[along] - b[size] / 2);
  if (list.length < 3) return boxes;
  const [first, last] = [list[0]![1], list.at(-1)![1]];
  const room = last[along] + last[size] - first[along];
  const gap = (room - list.reduce((sum, [, b]) => sum + b[size], 0)) / (list.length - 1);
  let at = first[along];
  return new Map(
    list.map(([id, b]) => {
      const box = { ...b, [along]: at };
      at += b[size] + gap;
      return [id, box];
    }),
  );
}

/** Where a part of the slide is: the box it is drawn in, and the place it was given to fill. */
export interface Spot {
  drawn: Box;
  place: Box;
  /** It puts what it holds in a grid. */
  grid?: boolean;
}

/** The place an element was given on the page, if it was. */
export function placeOf(e: Element): Box | undefined {
  const { x, y, w, h } = (movedTo(e) ?? e.box ?? {}) as Partial<Box>;
  return x === undefined ? undefined : { x, y: y!, w: w!, h: h! };
}

/**
 * Where the picked elements are now. A place written since the slide was last drawn counts, so two
 * quick commands add up.
 */
export function spots(slide: Slide, ids: string[], drawn: Map<string, Spot>): Map<string, Spot> {
  return new Map(
    parts(slide.elements).flatMap((e) => {
      const spot = drawn.get(e.id);
      if (!spot || !ids.includes(e.id)) return [];
      const place = placeOf(e) ?? spot.place;
      const by = { x: place.x - spot.place.x, y: place.y - spot.place.y };
      const sized = place.w !== spot.place.w || place.h !== spot.place.h;
      const now = { ...spot.drawn, x: spot.drawn.x + by.x, y: spot.drawn.y + by.y };
      return [[e.id, { place, drawn: sized ? place : now }]];
    }),
  );
}

/** Move elements by how `arrange` moves the boxes they are drawn in, all in one step. */
export function moveDrawn(
  doc: Y.Doc,
  slide: Slide,
  ids: string[],
  drawn: Map<string, Spot>,
  arrange: (boxes: Map<string, Box>) => Map<string, Box>,
) {
  const at = spots(slide, ids, drawn);
  const after = arrange(new Map([...at].map(([id, s]) => [id, s.drawn])));
  const next = parts(slide.elements).flatMap((e) => {
    const [from, to] = [at.get(e.id), after.get(e.id)];
    if (!from || !to) return [];
    const by = { x: to.x - from.drawn.x, y: to.y - from.drawn.y };
    if (Math.abs(by.x) + Math.abs(by.y) < 1e-4) return [];
    const place = { ...from.place, x: from.place.x + by.x, y: from.place.y + by.y };
    return [placed(e, place, from.place)];
  });
  if (next.length === 0) return;
  const places = new Map([...drawn].map(([id, s]) => [id, s.place]));
  const neighbours = keepNeighbours(
    slide,
    next.map((e) => e.id),
    places,
  );
  setElements(doc, slide.id, [...next, ...neighbours]);
}

/**
 * Whether an element was moved out of the place its layout, with these `zones`, gives it, or out of its
 * row, column or grid.
 */
export function isAstray(e: Element, zones: string[]): boolean {
  return !!movedTo(e) || (!!e.box && zones.includes(e.zone ?? ''));
}

/**
 * Put elements back in the places their layout gives them. The others of their zone go back too:
 * they share its room, and would otherwise be drawn over.
 */
export function putBack(doc: Y.Doc, slide: Slide, ids: string[], zones: string[]) {
  const astray = slide.elements.filter((e) => isAstray(e, zones) && e.box);
  const back = new Set(astray.filter((e) => ids.includes(e.id)).map((e) => e.zone));
  const next = astray.filter((e) => back.has(e.zone)).map(({ box: _, ...e }) => e as Element);
  next.push(...moved(slide, ids).map(unmoved));
  if (next.length > 0) setElements(doc, slide.id, next);
}

/** The ones of these that a person moved out of their row, column or grid. */
const moved = (slide: Slide, ids: string[]): Element[] =>
  ids.flatMap((id) => findElement(slide.elements, id) ?? []).filter((e) => movedTo(e));

/** Let the others fill the room that moved elements left, or keep it empty. */
export function closeGap(doc: Y.Doc, slide: Slide, ids: string[], closed: boolean) {
  const next = moved(slide, ids).map((e) => {
    const { closed: _was, ...at } = movedTo(e)!;
    return { ...e, moved: closed ? { ...at, closed } : at };
  });
  if (next.length > 0) setElements(doc, slide.id, next);
}

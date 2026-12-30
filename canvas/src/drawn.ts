// What of a slide is drawn. The layout leaves out an element for a zone it does not have, and a line
// to one that is not there.
import type { Element, Slide } from './deck';
import { around, findElement, isFlowing, partOf, within, type Box } from './edit';
import type { Model, Rendered } from './model';
import { isHint } from './slides';

const childrenOf = (e: Element) =>
  Array.isArray(e.children) ? (e.children as Element[]) : undefined;

/** The elements `keep` allows, inside groups too. */
function only(elements: Element[], keep: (e: Element) => boolean): Element[] {
  const out = elements.flatMap((e) => {
    if (!keep(e)) return [];
    const children = childrenOf(e);
    if (!children) return [e];
    const left = only(children, keep);
    return left === children ? [e] : [{ ...e, children: left }];
  });
  return out.length === elements.length && out.every((e, i) => e === elements[i]) ? elements : out;
}

const said = new WeakMap<Slide, Slide>();

/**
 * The slide with nothing in the boxes nobody has written in: hints on the canvas, nothing in a talk. One a
 * line joins, or that was waived to show as it is, counts as content. The same slide gives the same
 * answer.
 */
export function withoutHints(slide: Slide): Slide {
  const had = said.get(slide);
  if (had) return had;
  const lines = within(slide.elements).map((id) => findElement(slide.elements, id)!);
  const ends = lines.flatMap((e) =>
    [e.from, e.to].map((end) => (end as { element?: string })?.element),
  );
  // An empty text takes the same place, so what shares its zone stays where it was.
  const quiet = ({ build: _step, ...e }: Element) => ({ ...e, type: 'text', text: '' }) as Element;
  const hints = slide.elements.filter(
    (e) => isHint(e) && e.waived !== true && !ends.includes(e.id),
  );
  const elements = slide.elements.map((e) => (hints.includes(e) ? quiet(e) : e));
  const out = hints.length === 0 ? slide : { ...slide, elements };
  said.set(slide, out);
  return out;
}

/** The ids of what a line can join. */
const solid = (elements: Element[]): string[] =>
  elements.flatMap((e) => (e.type === 'connector' ? [] : [e.id, ...solid(childrenOf(e) ?? [])]));

const known = new WeakMap<Slide, { model: Model; slide: Slide }>();

/**
 * The slide with only what is drawn on it. The same slide gives the same answer, so it is not drawn
 * again for nothing.
 */
export function drawnPart(slide: Slide, model: Model): Slide {
  const had = known.get(slide);
  if (had?.model === model) return had.slide;
  const zones = new Set(model.zones(slide.layout).map((z) => z.name));
  const placed = only(
    slide.elements,
    (e) => e.type === 'connector' || !!e.box || isFlowing(e) || zones.has(String(e.zone)),
  );
  const there = new Set(solid(placed));
  const ends = (e: Element) => [e.from, e.to].map((end) => (end as { element?: string })?.element);
  const tied = only(
    placed,
    (e) => e.type !== 'connector' || ends(e).every((id) => id === undefined || there.has(id)),
  );
  // A group with nothing in it stays for the lines that join it, but it is not a step.
  const empty = (e: Element): boolean =>
    e.type === 'group' && (childrenOf(e)?.every(empty) ?? false);
  const still = (e: Element): Element => {
    const { build, ...rest } = e as Element & { build?: unknown };
    if (empty(e)) return build === undefined ? e : (rest as Element);
    const children = childrenOf(e);
    const left = children?.map(still);
    return left?.some((c, i) => c !== children![i]) ? { ...e, children: left } : e;
  };
  const made = tied.map(still);
  const elements = made.every((e, i) => e === tied[i]) ? tied : made;
  const out = elements === slide.elements ? slide : { ...slide, elements };
  known.set(slide, { model, slide: out });
  return out;
}

/** The element a drawn item belongs to: a chart's title and source are `<id>#exhibit` and `<id>#source`. */
export function elementOf(itemId: string): string {
  return itemId.split('#')[0]!;
}

/**
 * The box on the page of each part of a slide, from the drawing. A chart's exhibit title and source
 * line are carved out of its own box by the layout, so the union of its items is that box.
 */
export function boxesOn(slide: Slide, drawn: Rendered): Map<string, Box> {
  const parts = new Map<string, Box[]>();
  for (const item of drawn.items) {
    const top = partOf(slide, elementOf(item.id));
    if (top) parts.set(top.id, [...(parts.get(top.id) ?? []), item.rect]);
  }
  return new Map([...parts].map(([id, list]) => [id, around(list)!]));
}

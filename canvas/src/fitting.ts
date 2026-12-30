// Words that run past the end of their box, and the size at which they would not.
import type { Box } from './edit';
import type { Element, Slide } from './deck';
import type { Model } from './model';
import type { Sources } from './sources';

/** The smallest size words are set in to make them fit, in points: under it nobody reads them. */
const LEAST = 11;

/** The largest size of the pack that is smaller than what an element has and lets its words fit. */
export function fittingSize(
  model: Model,
  sources: Sources,
  slide: Slide,
  e: Element,
  place: Box,
  now: number,
): string | undefined {
  const smaller = model
    .theme()
    .sizes.filter(([, points]) => points < now && points >= LEAST)
    .sort(([, a], [, b]) => b - a);
  const none = { rows: {}, modules: {}, pictures: {}, facts: sources.knownFacts() };
  return smaller.find(([size]) => {
    // On its own, at the place it has beside its neighbours.
    const set = { ...e, box: place, style: { ...(e.style as object | undefined), size } };
    try {
      const { looks } = model.render({ ...slide, elements: [set] }, 1280, none, 'fit');
      return looks[e.id]?.over === 0;
    } catch {
      return false;
    }
  })?.[0];
}

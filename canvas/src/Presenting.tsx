import type { Element, Slide } from './deck';
import { Choice } from './Fields';
import { stepsOf } from './talk';

export const KINDS: [string, string][] = [
  ['none', 'None'],
  ['fade', 'Fade'],
  ['push', 'Push'],
];

type Group = Element & { children?: Element[] };

const own = (e: Element) => (typeof e.build === 'number' && e.build > 0 ? e.build : 0);
const inside = (e: Element) => ((e as Group).children ?? []) as Element[];

/** The steps an element and what it groups come in on; 0 is with the slide. */
const stepsIn = (e: Element): number[] => [
  own(e),
  ...inside(e)
    .flatMap(stepsIn)
    .filter((n) => n > 0),
];

/** The element on one step as a whole, with none of its own inside. */
function onStep({ build: _, ...rest }: Element, step: number): Element {
  const e = rest as Element;
  if (Array.isArray((e as Group).children)) e.children = inside(e).map((c) => onStep(c, 0));
  return step > 0 ? { ...e, build: step } : e;
}

/**
 * The steps to choose from: those in use, and one after them unless what is selected is already the
 * last one on its own, where that would change nothing.
 */
export function choicesFor(slide: Slide, picked: Element[]): number[] {
  const rest = slide.elements.filter((e) => !picked.some((p) => p.id === e.id));
  const others = stepsOf({ ...slide, elements: rest });
  const all = stepsOf(slide);
  const last = all.at(-1) ?? 0;
  const alone = last > 0 && !others.includes(last) && picked.every((e) => own(e) === last);
  return alone ? all : [...all, last + 1];
}

/** How the slide comes in when presenting or, with something selected, the step that appears on. */
export function Presenting({
  slide,
  drawn,
  picked,
  editable,
  onTransition,
  onChange,
}: {
  slide: Slide;
  /** The slide with only what is drawn on it, which is what a talk counts. */
  drawn: Slide;
  picked: Element[];
  editable: boolean;
  /** The kind of transition; null for none. */
  onTransition: (kind: string | null) => void;
  onChange: (elements: Element[]) => void;
}) {
  const transition = slide.transition as { kind?: string } | undefined;
  const now = new Set(picked.flatMap(stepsIn));
  const step = now.size === 1 ? String([...now][0]) : 'mixed';
  return (
    <section className="dk-properties" aria-label="Presenting">
      <h2>Presenting</h2>
      <fieldset disabled={!editable}>
        {picked.length === 0 ? (
          <Choice
            label="Transition"
            value={transition?.kind ?? 'none'}
            options={KINDS}
            onChange={(kind) => onTransition(kind === 'none' ? null : kind)}
          />
        ) : (
          <Choice
            label="Appears"
            value={step}
            options={[
              ['0', 'With the slide'],
              ...choicesFor(drawn, picked).map((n, i): [string, string] => [
                String(n),
                `On step ${i + 1}`,
              ]),
            ]}
            onChange={(value) => onChange(picked.map((e) => onStep(e, Number(value))))}
          />
        )}
      </fieldset>
    </section>
  );
}

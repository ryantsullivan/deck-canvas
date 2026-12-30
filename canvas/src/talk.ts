// Where a talk is: the slide on screen and how much of it has appeared. A slide's elements can come
// in one step at a time (`build` on the element); the rest of it is there from the start.
import type { Element, Slide } from './deck';
import { drawnPart, withoutHints } from './drawn';
import type { Model } from './model';

export interface Place {
  slide: string;
  /** Its position when it opened, for when it leaves the deck during the talk. */
  at: number;
  /** How many of its steps have appeared. */
  step: number;
}

type Built = Element & { build?: unknown; children?: Element[] };

function eachElement(elements: Element[], see: (e: Built) => void) {
  for (const e of elements as Built[]) {
    see(e);
    if (Array.isArray(e.children)) eachElement(e.children, see);
  }
}

const buildOf = (e: Built) => (typeof e.build === 'number' && e.build > 0 ? e.build : 0);

/** The steps of a slide, in order. Elements with the same number appear together. */
export function stepsOf(slide: Slide): number[] {
  const steps = new Set<number>();
  eachElement(slide.elements, (e) => buildOf(e) && steps.add(buildOf(e)));
  return [...steps].sort((a, b) => a - b);
}

/** The elements still to appear once `step` steps have. */
export function waiting(slide: Slide, step: number): string[] {
  const reached = step > 0 ? (stepsOf(slide)[step - 1] ?? Infinity) : 0;
  const ids: string[] = [];
  eachElement(slide.elements, (e) => buildOf(e) > reached && ids.push(e.id));
  return ids;
}

/** The slides to present: every one that is not skipped. */
export function presented(slides: Slide[], skipped: string[]): Slide[] {
  return slides.filter((s) => !skipped.includes(s.id));
}

/** The slides to present, each with only what is drawn: the rest would be steps with nothing to see. */
export function onScreen(slides: Slide[], skipped: string[], model: Model): Slide[] {
  return presented(slides, skipped).map((s) => drawnPart(withoutHints(s), model));
}

/** Open a slide by its position, before any of its steps. */
export function openAt(slides: Slide[], at: number): Place {
  const i = Math.min(Math.max(at, 0), slides.length - 1);
  return { slide: slides[i]?.id ?? '', at: i, step: 0 };
}

/** Where a talk from the open slide starts: there, or at the next slide that is not skipped. */
export function startAt(slides: Slide[], skipped: string[], open: string | undefined): Place {
  const before = slides.slice(
    0,
    Math.max(
      0,
      slides.findIndex((s) => s.id === open),
    ),
  );
  return openAt(presented(slides, skipped), presented(before, skipped).length);
}

/** The place in the deck as it is now: people and Claude can change it during the talk. */
export function settled(slides: Slide[], place: Place): Place {
  const at = slides.findIndex((s) => s.id === place.slide);
  if (at < 0) return openAt(slides, place.at);
  return { slide: place.slide, at, step: Math.min(place.step, stepsOf(slides[at]!).length) };
}

/** The next step, or the next slide after the last one. Stays at the end of the deck. */
export function forward(slides: Slide[], place: Place): Place {
  const now = settled(slides, place);
  const slide = slides[now.at];
  if (slide && now.step < stepsOf(slide).length) return { ...now, step: now.step + 1 };
  return now.at < slides.length - 1 ? openAt(slides, now.at + 1) : now;
}

/** The step before, or the slide before with everything on it. Stays at the start of the deck. */
export function back(slides: Slide[], place: Place): Place {
  const now = settled(slides, place);
  if (now.step > 0) return { ...now, step: now.step - 1 };
  const before = slides[now.at - 1];
  return before ? { slide: before.id, at: now.at - 1, step: stepsOf(before).length } : now;
}

export type Blank = 'black' | 'white' | null;

export interface TalkActions {
  forward: () => void;
  back: () => void;
  /** Open a slide by its position, counted from 0. */
  open: (at: number) => void;
  blank: (color: Blank) => void;
  fullScreen?: () => void;
  end?: () => void;
  /** Open the presenter view. */
  presenter?: () => void;
  /** Show or hide the pointer on the slide. */
  pointer?: () => void;
  /** Start the timer again from zero. */
  restart?: () => void;
}

const FORWARD = ['ArrowRight', 'ArrowDown', 'PageDown', 'Enter', ' ', 'n'];
const BACK = ['ArrowLeft', 'ArrowUp', 'PageUp', 'Backspace', 'p'];

/** The keys a closed list has for itself. */
const IN_LIST = /^(Arrow(Up|Down)|Enter| |[a-z\d])$/i;

/** Whether a list shows its choices, as far as the browser says. */
const isOpen = (list: HTMLElement) => !CSS.supports('selector(:open)') || list.matches(':open');

/** The keys of a talk. A slide's number and then Enter opens that slide. */
export function talkKeys(actions: () => TalkActions): (e: KeyboardEvent) => void {
  let typed = '';
  return (e) => {
    // Shift is part of typing a number on some keyboards.
    if (e.metaKey || e.ctrlKey || e.altKey || e.key === 'Shift') return;
    // A focused button or list has these keys for itself.
    const on = e.target instanceof HTMLElement ? e.target : null;
    // An open list has them on one of its options.
    const list = on?.closest('select');
    if (list && (isOpen(list) || IN_LIST.test(e.key))) return;
    // Up and Down scroll long notes; the other keys, which clickers send, still move the talk.
    if (/^Arrow(Up|Down)$/.test(e.key) && on?.matches('.dk-presenter-notes')) {
      if (on.scrollHeight > on.clientHeight) return;
    }
    if ((e.key === 'Enter' || e.key === ' ') && on?.closest('button')) return;
    const act = actions();
    const number = typed;
    typed = /^\d$/.test(e.key) ? typed + e.key : '';
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (key === 'Enter' && number) act.open(Number(number) - 1);
    else if (key === ' ' && e.shiftKey) act.back();
    else if (FORWARD.includes(key)) act.forward();
    else if (BACK.includes(key)) act.back();
    else if (key === 'Home') act.open(0);
    else if (key === 'End') act.open(Infinity);
    else if (key === 'b' || key === '.') act.blank('black');
    else if (key === 'w' || key === ',') act.blank('white');
    else if (key === 'f' && act.fullScreen) act.fullScreen();
    else if (key === 'Escape' && act.end) act.end();
    else if (key === 's' && act.presenter) act.presenter();
    else if (key === 'l' && act.pointer) act.pointer();
    else if (key === 'r' && act.restart) act.restart();
    else return;
    e.preventDefault();
  };
}

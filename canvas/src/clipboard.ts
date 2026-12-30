// What a copy holds and how it goes in again: elements of a slide, or a whole slide with its notes.
// It travels as HTML with the deck's own JSON in an attribute, so it survives going from one deck, tab
// or browser window to another, and other programs still get the words.
import type * as Y from 'yjs';
import type { Element, Slide } from './deck';
import { placeOf } from './arrange';
import { textOfCell } from './datagrid';
import {
  around,
  boxed,
  carried,
  isBox,
  isFlowing,
  keepWithin,
  parts,
  person,
  unmoved,
  within,
  writeSlide,
  type Box,
} from './edit';
import { bare } from './markup';
import type { Model, Said } from './model';
import { textOf } from './cells';
import { newId } from './slides';

type Spot = [number, number];
type Line = Spot[];

/** An element as copied: with the box it was drawn in, for where it cannot have its zone. */
interface Copied {
  element: Element;
  box?: Box;
}

export interface Clip {
  /** The project's engine and the deck it came from, for the files it reads. */
  from: { origin: string; deck: string };
  files: string[];
  elements?: Copied[];
  /** The rules for looks of the slide those are from, which their classes name. */
  css?: string;
  slide?: Slide;
  notes?: string;
  /** The slides copied after this one, each a copy of its own. */
  more?: Clip[];
  /** What the facts it cites say, for a deck that does not have them; none when they were not read. */
  facts?: Said;
}

const ATTRIBUTE = 'data-deck-canvas';
/** A citation of a fact, as the deck model reads it. */
const CITATION = /\{\{fact:([\p{L}\p{N}_.-]+)\}\}/gu;
const WHOLE = /^\{\{fact:([\p{L}\p{N}_.-]+)\}\}$/u;
const STEP = 0.25;

type End = { element?: string; x?: number; y?: number };

/** The elements a group holds. */
const inside = (e: Element) => (Array.isArray(e.children) ? (e.children as Element[]) : []);

/**
 * An element whose lines end where they were drawn when they join something left behind. `own`
 * takes a point of the page to the element's own coordinates, which a group sets for what it holds.
 */
function freed(
  e: Element,
  place: Box | undefined,
  held: Set<string>,
  lines: Map<string, Line>,
  own: (at: Spot) => Spot,
  places: Map<string, Box>,
): Element {
  const line = lines.get(e.id);
  if (e.type === 'connector' && line) {
    const end = (value: unknown, at: Spot) => {
      const joined = (value as End).element;
      const [x, y] = own(at);
      return joined === undefined || held.has(joined) ? value : { x, y };
    };
    return { ...e, from: end(e.from, line[0]!), to: end(e.to, line.at(-1)!) };
  }
  // What a box holds has its places on the page.
  if (isBox(e)) {
    const children = inside(e).map((c) =>
      freed(c, placeOf(c) ?? places.get(c.id), held, lines, own, places),
    );
    return { ...e, children };
  }
  const solid = inside(e).flatMap((c) => (c.type !== 'connector' && c.box ? [c.box as Box] : []));
  const from = around(solid);
  if (!from || !place) return e;
  const children = inside(e).map((c) =>
    freed(
      c,
      c.box as Box | undefined,
      held,
      lines,
      (at) => {
        const [x, y] = own(at);
        return [
          from.x + ((x - place.x) * from.w) / (place.w || 1),
          from.y + ((y - place.y) * from.h) / (place.h || 1),
        ];
      },
      places,
    ),
  );
  return { ...e, children };
}

/** Copy elements of a slide. A line to something left behind ends where it was drawn. */
export function copyElements(
  model: Model,
  deck: string,
  slide: Slide,
  ids: string[],
  places: Map<string, Box>,
  lines: Map<string, Line>,
  facts?: Said,
): Clip {
  const picked = parts(slide.elements).filter((e) => ids.includes(e.id));
  const held = new Set(within(picked));
  const elements = picked.map((e): Copied => {
    // Its own box is newer than the drawing when it has just changed.
    const box = placeOf(e) ?? places.get(e.id);
    return { element: freed(e, box, held, lines, (at) => at, places), box };
  });
  const css = typeof slide.css === 'string' ? slide.css : undefined;
  return {
    from: { origin: location.origin, deck },
    elements,
    ...(css && picked.some(isFlowing) ? { css } : {}),
    files: files(model, picked),
    facts: cited({ elements }, facts),
  };
}

/** Copy a slide with its notes. */
export function copySlide(
  model: Model,
  deck: string,
  slide: Slide,
  facts: Said | undefined,
  notes?: string,
): Clip {
  return {
    from: { origin: location.origin, deck },
    slide,
    notes,
    files: files(model, slide.elements),
    facts: cited({ slide, notes }, facts),
  };
}

function files(model: Model, elements: Element[]): string[] {
  const { csvs, modules, pictures } = model.needs({ id: 's', layout: 'blank', elements });
  return [...csvs, ...modules, ...pictures];
}

const plain = (text: unknown) =>
  String(text ?? '')
    .split('\n')
    .map(bare)
    .join('\n');

/** The words of a slide or of some elements, for other programs: text and rows of cells. */
function wordsOf(elements: Element[]): (string | string[][])[] {
  return elements.flatMap((e) => {
    if (e.type === 'group' || isBox(e)) return wordsOf(inside(e));
    if (e.type === 'table' && Array.isArray(e.rows))
      return [
        e.rows.filter(Array.isArray).map((row: unknown[]) => row.map((c) => plain(textOfCell(c)))),
      ];
    return typeof e.text === 'string' && e.type !== 'placeholder' ? [plain(e.text)] : [];
  });
}

/** What the deck model shows for a fact it does not have. */
const unknown = (key: string) => `[${key.replace(/[_.]/g, ' ')}]`;

/** The facts a copy cites. */
function cited(copy: Omit<Clip, 'from' | 'files'>, facts?: Said): Said | undefined {
  if (!facts) return undefined;
  const keys = new Set([...JSON.stringify(copy).matchAll(CITATION)].map((m) => m[1]!));
  return Object.fromEntries(Object.entries(facts).filter(([key]) => keys.has(key)));
}

/**
 * A copy with what its facts say in place of the citations. One its deck does not have shows its
 * name, as it did there: left as it is, it would take another deck's number.
 */
export function settled(clip: Clip): Clip {
  const facts = clip.facts ?? {};
  const words = (text: string) =>
    text.replace(CITATION, (_, key: string) =>
      Object.hasOwn(facts, key) ? facts[key]!.text : unknown(key),
    );
  const walk = (value: unknown): unknown => {
    if (typeof value === 'string') return words(value);
    if (Array.isArray(value)) return value.map(walk);
    if (!value || typeof value !== 'object') return value;
    const out = Object.fromEntries(Object.entries(value).map(([k, v]) => [k, walk(v)]));
    const rows = (value as { data?: { rows?: unknown[][] } }).data?.rows;
    if (!Array.isArray(rows)) return out;
    // A chart's cell that is one citation is a number, and its first row and column are names.
    const cell = (v: unknown, r: number, c: number) => {
      const key = typeof v === 'string' && r > 0 && c > 0 && WHOLE.exec(v.trim())?.[1];
      return key && Object.hasOwn(facts, key) ? facts[key]!.value : walk(v);
    };
    return {
      ...out,
      data: {
        ...(out.data as object),
        rows: rows.map((row, r) => row.map((v, c) => cell(v, r, c))),
      },
    };
  };
  const { slide, elements, notes } = clip;
  const now = walk({ slide, elements, notes }) as Pick<Clip, 'slide' | 'elements' | 'notes'>;
  return { ...clip, ...now, facts: {} };
}

/** Put a copy on the clipboard of a copy or cut event. */
export function writeClip(data: DataTransfer, clip: Clip) {
  const words = [clip, ...(clip.more ?? [])].flatMap((c) => {
    const read = settled(c);
    return wordsOf(read.slide?.elements ?? read.elements!.map((e) => e.element));
  });
  const box = document.createElement('div');
  box.setAttribute(ATTRIBUTE, JSON.stringify(clip));
  for (const part of words) {
    if (typeof part === 'string') {
      for (const line of part.split('\n'))
        box.appendChild(document.createElement('p')).textContent = line;
      continue;
    }
    const table = box.appendChild(document.createElement('table'));
    for (const row of part) {
      const tr = table.insertRow();
      for (const cell of row) tr.insertCell().textContent = cell;
    }
  }
  data.setData('text/html', box.outerHTML);
  const text = words.map((part) => (typeof part === 'string' ? part : textOf(part)));
  data.setData('text/plain', text.join('\n'));
}

/** The copy some HTML from the clipboard holds, if it came from a deck. */
export function readClip(html: string): Clip | null {
  if (!html.includes(ATTRIBUTE)) return null;
  const page = new DOMParser().parseFromString(html, 'text/html');
  try {
    const text = page.querySelector(`[${ATTRIBUTE}]`)?.getAttribute(ATTRIBUTE);
    const clip = JSON.parse(text ?? '') as Clip;
    const element = (e: Element) => typeof e.id === 'string' && typeof e.type === 'string';
    const whole = (clip: Clip) =>
      typeof clip.from.deck === 'string' &&
      Array.isArray(clip.files) &&
      (clip.slide
        ? typeof clip.slide.layout === 'string' && clip.slide.elements.every(element)
        : clip.elements!.every((c) => element(c.element)));
    const more = clip.more ?? [];
    return whole(clip) && more.every((c) => c.slide && whole(c)) ? clip : null;
  } catch {
    return null;
  }
}

/**
 * Bring the files a copy reads into this deck, and return the copy reading them from there, with why
 * any could not come along.
 */
export async function bringFiles(
  copied: Clip,
  deck: string,
): Promise<{ clip: Clip; missing: string[] }> {
  const { origin, deck: from } = copied.from;
  const here = origin === location.origin;
  if (here && from === deck) return { clip: copied, missing: [] };
  // Another deck has its own facts, where the same key may say something else.
  const clip = settled(copied);
  const { slide: s, elements: es, notes, facts } = copied;
  const keys = [...JSON.stringify({ s, es, notes }).matchAll(CITATION)].map((m) => m[1]!);
  const gone = facts ? [...new Set(keys)].filter((key) => !Object.hasOwn(facts, key)) : [];
  const lost = gone.map((key) => `its deck has no fact \`${key}\``);
  if (!facts && keys.length > 0)
    lost.push('the facts of its deck could not be read, so copy it again for its numbers');
  if (clip.files.length === 0) return { clip, missing: lost };
  const brought = here
    ? await bring(from, deck, clip.files)
    : { files: {}, missing: clip.files.map((f) => `\`${f}\` is in another project`) };
  /** Where a file is now. One left behind is never looked for here, where its name may be another's. */
  const at = (file: unknown) => brought.files[file as string];
  const gap = (e: Element, file: unknown): Element => {
    const { id, name, zone, box } = e;
    const kept = JSON.parse(JSON.stringify({ id, name, zone, box })) as { id: string };
    return { ...kept, type: 'placeholder', text: `\`${String(file)}\` did not come along` };
  };
  const moved = (e: Element): Element => {
    if (Array.isArray(e.children)) return { ...e, children: inside(e).map(moved) };
    if (e.type === 'image') return at(e.src) ? { ...e, src: at(e.src) } : gap(e, e.src);
    if (e.type === 'chart') {
      const csv = (e.data as { csv?: string } | undefined)?.csv;
      if (!csv) return e;
      return at(csv) ? { ...e, data: { ...(e.data as object), csv: at(csv) } } : gap(e, csv);
    }
    if (e.type !== 'diagram') return e;
    const file = `diagrams/${String(e.module)}.jsx`;
    if (!at(file)) return gap(e, file);
    if (e.rows && !at(e.rows)) return gap(e, e.rows);
    const module = at(file)!.slice('diagrams/'.length, -'.jsx'.length);
    return { ...e, module, ...(e.rows ? { rows: at(e.rows) } : {}) };
  };
  const { elements, slide } = clip;
  return {
    clip: {
      ...clip,
      elements: elements?.map((c) => ({ ...c, element: moved(c.element) })),
      slide: slide && { ...slide, elements: slide.elements.map(moved) },
    },
    missing: [...brought.missing, ...lost],
  };
}

/** Ask the engine to copy files from one deck of the project to another. */
async function bring(
  from: string,
  to: string,
  files: string[],
): Promise<{ files: Record<string, string>; missing: string[] }> {
  const response = await fetch('/api/deck/bring', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ from, to, files }),
  });
  if (!response.ok) throw new Error(await response.text());
  return (await response.json()) as { files: Record<string, string>; missing: string[] };
}

/** An element and all it holds under new ids, with the lines among them still joined. */
function renamed(e: Element, ids: Map<string, string>): Element {
  const end = (value: unknown) => {
    const id = ids.get((value as End | undefined)?.element ?? '');
    return id ? { ...(value as End), element: id } : value;
  };
  return {
    ...e,
    id: ids.get(e.id)!,
    ...(e.type === 'connector' ? { from: end(e.from), to: end(e.to) } : {}),
    ...(Array.isArray(e.children)
      ? { children: (e.children as Element[]).map((c) => renamed(c, ids)) }
      : {}),
  };
}

const isTitle = (e: Element): boolean =>
  ((e.zone === 'title' || e.tag === 'h1') && e.type !== 'placeholder') || inside(e).some(isTitle);

/** An element that looks like the title it was, or holds one that does, but is not the title. */
function untitled(e: Element): Element {
  if (Array.isArray(e.children)) return { ...e, children: inside(e).map(untitled) };
  if (e.zone !== 'title' && e.tag !== 'h1') return e;
  const { zone: _title, tag: _tag, ...rest } = e;
  return { ...rest, style: { size: 'title', ...(e.style as object | undefined) } } as Element;
}

/** Words from rows and columns, which are small there, stay as small in a box of their own. */
function asSet(e: Element): Element {
  const { size } = (e.style ?? {}) as { size?: string };
  const plain = isFlowing(e) && e.type === 'text' && !e.tag && !e.class && !size;
  return plain ? { ...e, style: { ...(e.style as object | undefined), size: 'read' } } : e;
}

const CLASS = /\.([\w-]+)/g;
const classesIn = (selector: string) => [...selector.matchAll(CLASS)].map((m) => m[1]!);

/** The rules of a slide with those that `made` needs from another; nothing when it has them all. */
function rulesFor(made: Element[], from: string, css: string): string | undefined {
  if (!from || from === css) return undefined;
  const rules = (text: string) => text.match(/[^{}]+\{[^{}]*\}/g) ?? [];
  const nameOf = (rule: string) => rule.slice(0, rule.indexOf('{'));
  const known = new Set(rules(css).flatMap((rule) => classesIn(nameOf(rule))));
  const text = JSON.stringify(made);
  const used = (name: string) => new RegExp(`(?<![\\w-])${name}(?![\\w-])`).test(text);
  const more = rules(from).filter((rule) => {
    const names = classesIn(nameOf(rule));
    return names.length > 0 && names.every(used) && !names.some((name) => known.has(name));
  });
  if (more.length === 0) return undefined;
  return [css.trimEnd(), ...more.map((rule) => rule.trim())].filter(Boolean).join('\n');
}

/** Where something is: the corner of its box, or the free start of a line. */
function spotOf({ element: e, box }: Copied): Spot[] {
  const at = e.type === 'connector' ? (e.from as End | undefined) : box;
  return at?.x === undefined || at.y === undefined ? [] : [[at.x, at.y]];
}

/** How far aside of where they were elements go, all together, to cover nothing exactly. */
function stepAside(moving: Copied[], there: Spot[]): Spot {
  const all = around(moving.flatMap((c) => (c.box && c.element.type !== 'connector' ? c.box : [])));
  const spots = moving.flatMap(spotOf);
  const free = ([dx, dy]: Spot) =>
    !spots.some(([x, y]) =>
      there.some(([a, b]) => Math.abs(a - x - dx) < 0.05 && Math.abs(b - y - dy) < 0.05),
    );
  for (let i = 0; i <= 40; i++) {
    // Down to the right, and once the edge of the page is in the way, up to the left.
    const by = STEP * (i <= 20 ? i : 20 - i);
    const box = all && keepWithin({ ...all, x: all.x + by, y: all.y + by });
    const step: Spot = box ? [box.x - all.x, box.y - all.y] : [by, by];
    if (free(step)) return step;
  }
  // Something as large as the page has nowhere to go on it.
  return [STEP, STEP];
}

/**
 * Put copied elements on a slide and return their new ids. One from a zone goes in that zone of this
 * slide when nothing but a placeholder is there, in its place; the rest go where they were, a step
 * aside from anything of the same place. `there` is where things are drawn on the slide, and `from`
 * the rules for looks of the slide they are from.
 */
export function pasteElements(
  doc: Y.Doc,
  slide: Slide,
  copied: Copied[],
  zones: string[],
  there: Spot[],
  from?: string,
): string[] {
  let titled = slide.elements.some(isTitle);
  const clips = copied.map((c) => {
    const element = titled ? untitled(c.element) : c.element;
    titled ||= isTitle(element);
    return { ...c, element };
  });

  const held = (e: Element): unknown[] => [
    e.type !== 'placeholder' && e.zone,
    ...inside(e).flatMap(held),
  ];
  const full = new Set(slide.elements.flatMap(held));
  const fills = ({ element: { zone } }: Copied) =>
    typeof zone === 'string' && zones.includes(zone) && !full.has(zone);
  // The first to fill a zone stands in for its placeholder, with the lines that join it.
  const gaps = new Map<string, string>();
  for (const e of slide.elements) {
    if (e.type !== 'placeholder') continue;
    const first = clips.find((c) => fills(c) && c.element.zone === e.zone);
    if (first && !gaps.has(first.element.id)) gaps.set(first.element.id, e.id);
  }

  const ids = new Map(gaps);
  const used = JSON.stringify(slide);
  for (const id of within(clips.map((c) => c.element))) {
    if (ids.has(id)) continue;
    const taken = (x: string) => used.includes(`"${x}"`) || [...ids.values()].includes(x);
    ids.set(id, newId('e', taken));
  }

  const inZone = (c: Copied) => fills(c) && !c.element.box;
  const spots = slide.elements.flatMap((e) => spotOf({ element: e, box: placeOf(e) }));
  const [dx, dy] = stepAside(
    clips.filter((c) => !inZone(c)),
    [...there, ...spots],
  );
  const shifted = (value: unknown) => {
    const { x, y } = value as End;
    return x === undefined || y === undefined ? value : { x: x + dx, y: y + dy };
  };
  const made = clips.map((c): Element => {
    const e = renamed(c.element, ids);
    if (e.type === 'connector') return { ...e, from: shifted(e.from), to: shifted(e.to) };
    if (inZone(c) || !c.box) return e;
    const whole = isBox(e) ? carried(e, null, { x: dx, y: dy }) : e;
    return boxed(asSet(whole), { ...c.box, x: c.box.x + dx, y: c.box.y + dy });
  });
  const css = rulesFor(made, from ?? '', typeof slide.css === 'string' ? slide.css : '');

  const elements = doc.getMap('elements');
  const slides = doc.getMap('slides');
  person(doc, () => {
    const text = slides.get(slide.id);
    if (typeof text !== 'string') return;
    const meta = JSON.parse(text) as { elements: string[] };
    for (const e of made) elements.set(`${slide.id}/${e.id}`, JSON.stringify(e));
    const added = made.map((e) => e.id).filter((id) => !meta.elements.includes(id));
    const next = { ...meta, ...(css ? { css } : {}), elements: [...meta.elements, ...added] };
    slides.set(slide.id, JSON.stringify(next));
  });
  return made.map((e) => e.id);
}

/** A box whose parts all stand where its rows and columns put them. */
const inRows = (e: Element): Element =>
  isBox(e) ? { ...e, children: inside(e).map((c) => inRows(unmoved(c))) } : e;

/** Copy elements that stand in rows and columns to right after each, and return the new ids. */
export function repeated(doc: Y.Doc, slide: Slide, picked: string[]): string[] {
  const made: string[] = [];
  const used = JSON.stringify(slide);
  const walk = (list: Element[]): Element[] =>
    list.flatMap((e) => {
      const own = isBox(e) ? { ...e, children: walk(inside(e)) } : e;
      if (!picked.includes(e.id)) return [own];
      const ids = new Map<string, string>();
      for (const id of within([e]))
        ids.set(
          id,
          newId('e', (x) => used.includes(`"${x}"`) || [...ids.values(), ...made].includes(x)),
        );
      // What was dragged to a place on this one would lie over it, so in the copy it is in its row.
      const copy = inRows(renamed(e, ids));
      made.push(copy.id);
      return [own, copy];
    });
  writeSlide(doc, { ...slide, elements: walk(slide.elements) });
  return made;
}

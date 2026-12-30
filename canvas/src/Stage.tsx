import { LONG_PRESS_ROOM, type MenuEntry } from '@canvas/design';
import {
  type CSSProperties,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent,
} from 'react';
import { flushSync } from 'react-dom';
import type * as Y from 'yjs';
import {
  added,
  movedCell,
  namesOf,
  NO_KEYS,
  pastedCells,
  rowsIn,
  setCells,
  textOfCell,
  type At,
  type TableNames,
} from './datagrid';
import type { Element, Slide } from './deck';
import type { Look, Model, Rendered, Spotted } from './model';
import type { Part } from './threads';
import type { Sources } from './sources';
import { SlideView } from './SlideView';
import { placeOf, type Spot } from './arrange';
import { settleMove, settleResize, type Guide, type Point } from './snapping';
import {
  PAGE_H,
  PAGE_W,
  around,
  findElement,
  isBox,
  isFlowing,
  keepNeighbours,
  leastAround,
  movedEnds,
  movedLine,
  partOf,
  parts,
  placed,
  removeElements,
  rowed,
  same,
  setElements,
  snap,
  stretched,
  movedTo,
  wayTo,
  within,
  withInner,
  writeSlide,
  type Box,
} from './edit';
import { boxesOn, elementOf } from './drawn';
import { dropAt, rowsOn, type Drop } from './rows';
import { canJoin, ended, followed, restAt, SIDES, type Side } from './lines';
import { aloud } from './aloud';
import { isGap, wordsPlace } from './insert';
import { accentShows } from './paints';
import { forPoints } from './samples';
import { isHint, saidIn, waitingBoxes, withCell, withWords } from './slides';
import { typingStep } from './pause';
import { Marks, type Mark } from './Marks';
import { lettering, TypeInPlace } from './TypeInPlace';

/** Elements to select, and whether to go on with them from the keyboard or type in the first. */
export interface Focus {
  ids: string[];
  then?: 'keys' | 'type';
  /** A part of the diagram it selects. */
  part?: string;
}

/** What the person is in the middle of on the slide. */
export type Doing = 'typing' | 'moving' | null;

/** The requests a stage has answered, so one opened later does not answer them again. */
const handled = new WeakSet<Focus>();

/** What is pulled to resize an element: a corner, or a side, which leaves the other way alone. */
type Corner = 'nw' | 'ne' | 'sw' | 'se' | 'n' | 'e' | 's' | 'w';

const CORNERS: Corner[] = ['nw', 'ne', 'sw', 'se'];
const EDGES: Corner[] = ['n', 'e', 's', 'w'];

/** The ways a corner or side can go. */
const pullsOn = (c: Corner) => ({ x: /[ew]/.test(c), y: /[ns]/.test(c) });

/** How far a press moves before it is a drag, in pixels. A finger that holds for the menu wobbles. */
const starts = (e: { pointerType: string }) => (e.pointerType === 'mouse' ? 3 : LONG_PRESS_ROOM);

interface Drag {
  /** Where the pointer went down, in inches. */
  from: { x: number; y: number };
  /** The places of what is being moved or resized, by top-level id, as they started. */
  start: Map<string, Box>;
  corner: Corner | null;
  /** The box around several things that are resized together, and the least it is made. */
  whole?: { box: Box; least: { w: number; h: number } };
  /** How far it has moved, in inches, to where it settles; null until it passes the threshold. */
  delta: { x: number; y: number } | null;
  /** Whether the person holds the key that turns settling off. */
  free: boolean;
  /** What it settled on. */
  guides: Guide[];
  /** Between which two boxes of a row, a column or a grid it would go. */
  drop?: Drop;
  /** The element pressed, which alone stays selected if the press does not become a drag. */
  pressed: string | null;
  /** Whether it was selected before the press. */
  again: boolean;
}

/** The end of a line being pulled to another place. */
interface Pull {
  line: Element;
  side: Side;
  /** Where the other end is drawn. */
  opposite: Point;
  /** Where the pointer went down. */
  from: Point;
  /** What it would follow, or where it would be; null until it passes the threshold. */
  to: string | Point | null;
}

/** The smallest an element is made, in inches. */
const LEAST = 0.25;

/** A box moved, or resized by a corner. */
function moved(
  box: Box,
  d: { x: number; y: number },
  corner: Corner | null,
  keepShape = false,
  free = false,
  least = { w: LEAST, h: LEAST },
): Box {
  if (!corner) return { ...box, x: box.x + d.x, y: box.y + d.y };
  const left = corner.includes('w');
  const top = corner.includes('n');
  const { x, y } = box;
  if (keepShape) {
    // The side dragged further, for the shape, sets the size; the opposite corner stays.
    const wide = 1 + (left ? -d.x : d.x) / box.w;
    const tall = 1 + (top ? -d.y : d.y) / box.h;
    const scale = Math.abs(wide - 1) >= Math.abs(tall - 1) ? wide : tall;
    const w = Math.max(LEAST, free ? box.w * scale : snap(box.w * scale));
    const h = (w * box.h) / box.w;
    return { x: left ? x + box.w - w : x, y: top ? y + box.h - h : y, w, h };
  }
  const on = pullsOn(corner);
  const w = on.x ? Math.max(least.w, box.w + (left ? -d.x : d.x)) : box.w;
  const h = on.y ? Math.max(least.h, box.h + (top ? -d.y : d.y)) : box.h;
  return { x: left ? x + box.w - w : x, y: top ? y + box.h - h : y, w, h };
}

/** How near a drag comes to a line before it settles on it, in pixels. */
const SETTLE_PX = 6;

/** Where a guide is drawn: a line across the page or a gap along it. */
function guideBox(g: Guide): Box {
  const upright = (g.axis === 'x') === (g.kind === 'line');
  const long = g.kind === 'line' ? g.to - g.from : g.size;
  const [x, y] = g.axis === 'x' ? [g.at, g.from] : [g.from, g.at];
  return { x, y, w: upright ? 0 : long, h: upright ? long : 0 };
}

/** How far from a connector's line a press still picks it, in inches. */
const REACH = 0.08;

/** The distance from a point to a line of straight pieces. */
function distance(p: { x: number; y: number }, line: [number, number][]): number {
  let least = Infinity;
  for (let i = 1; i < line.length; i++) {
    const [[ax, ay], [bx, by]] = [line[i - 1]!, line[i]!];
    const [dx, dy] = [bx - ax, by - ay];
    const length = dx * dx + dy * dy;
    const t = length ? Math.min(1, Math.max(0, ((p.x - ax) * dx + (p.y - ay) * dy) / length)) : 0;
    least = Math.min(least, Math.hypot(p.x - ax - t * dx, p.y - ay - t * dy));
  }
  return least;
}

/** Where the box around several things is as it is resized. */
const resized = ({ box, least }: NonNullable<Drag['whole']>, d: Point, corner: Corner) =>
  moved(box, d, corner, false, false, least);

/** The element moved or resized from its place; null when it follows others and cannot be moved. */
function shifted(
  e: Element,
  place: Box | undefined,
  d: { x: number; y: number },
  corner: Corner | null,
  free = false,
  whole?: Drag['whole'],
): Element | null {
  if (whole && corner) {
    const to = resized(whole, d, corner);
    if (e.type === 'connector') return movedEnds(e, (at) => stretched(at, whole.box, to));
    return place ? placed(e, stretched(place, whole.box, to)) : null;
  }
  if (e.type === 'connector') return corner ? null : movedLine(e, d);
  if (!place) return null;
  return placed(e, moved(place, d, corner, keepsShape(e), free), corner ? undefined : place);
}

/** The ends of a line that are at a place of their own, not at an element. */
function freeEnds(line: Element): Box[] {
  return [line.from, line.to].flatMap((end) => {
    const at = end as { x?: number; y?: number } | undefined;
    return at?.x !== undefined && at.y !== undefined ? [{ x: at.x, y: at.y, w: 0, h: 0 }] : [];
  });
}

/** The words a person can type in an element, or null for one that holds none. */
export function wordsOf(e: Element | undefined): string | null {
  if (typeof e?.text === 'string') return e.text;
  return e?.type === 'shape' ? '' : null;
}

/** The space inside a cell of a table, in inches (crates/deck-model/src/table.rs). */
const CELL_X = 0.08;
const CELL_Y = 0.06;

/** From how many characters on it is long text, which the rest of the page steps back for. */
const LONG = 240;

/** How long after an input method settled its words they go on in the field, in milliseconds. */
const PAUSE = 250;

/** How far the slide goes by for an arrow key when nothing is selected, in pixels. */
const SCROLL = 40;

/** How far from its words a press still means a label of a diagram, in inches. */
const LABEL_REACH = 0.1;

const grown = (b: Box, by: number): Box => ({
  x: b.x - by,
  y: b.y - by,
  w: b.w + 2 * by,
  h: b.h + 2 * by,
});

const holds = (a: Box, b: Box) =>
  a.x <= b.x + 1e-6 &&
  a.y <= b.y + 1e-6 &&
  a.x + a.w >= b.x + b.w - 1e-6 &&
  a.y + a.h >= b.y + b.h - 1e-6;

/** The smallest of some parts or labels under a point: a part can lie inside the bounds of another. */
function under<S extends Spotted>(spots: S[], p: Point, reach = 0): S | undefined {
  const at = { ...p, w: 0, h: 0 };
  const area = (s: S) => s.rect.w * s.rect.h;
  return spots.filter((s) => holds(grown(s.rect, reach), at)).sort((a, b) => area(a) - area(b))[0];
}

/** The place a label is typed in: around its words, with room for more of them. */
function roomFor({ rect, look }: { rect: Box; look: { align: string } }): Box {
  const w = Math.max(1.5, rect.w * 1.6);
  const x = { left: rect.x, center: rect.x + (rect.w - w) / 2, right: rect.x + rect.w - w };
  const from = x[look.align as keyof typeof x] ?? x.center;
  return { x: from, y: rect.y - 0.04, w, h: rect.h + 0.08 };
}

/** The text of an element as it is set on the slide, for the field it is typed in. */
function lookOf(look: Pick<Look, 'size' | 'bold' | 'align'> | undefined): CSSProperties {
  if (!look) return {};
  return {
    // A point is a 72nd of an inch, and the field's container is as wide as the page.
    fontSize: `${(look.size / 72 / PAGE_W) * 100}cqw`,
    fontWeight: look.bold ? 700 : undefined,
    textAlign: look.align,
  };
}

/** A picture shown whole keeps its shape as its corners are dragged; one that covers is cropped. */
function keepsShape(e: Element | undefined): boolean {
  return e?.type === 'image' && e.fit !== 'cover';
}

/**
 * The current slide, editable: click to select (Shift adds), drag to move, drag a corner to
 * resize, double-click text to retype it, Delete to remove, arrow keys to nudge. A drag settles on
 * what is around it, or on the grid; an element placed by its zone keeps the place the person gives
 * it. Enter retypes what is selected, and picture files dropped on the slide are handed on.
 */
export function Stage({
  doc,
  model,
  sources,
  slide,
  label,
  editable,
  onSelect,
  onPlaces,
  onType,
  onDoing,
  focus,
  onQuote,
  onPictures,
  onOpen,
  onLabel,
  onWords,
  onPart,
  claude,
  marks = [],
  onMark,
  markMenu,
  onSpeak,
}: {
  doc: Y.Doc;
  model: Model;
  sources: Sources;
  slide: Slide;
  label: string;
  /** False while the page is not in step with the engine: nothing is written then. */
  editable: boolean;
  onSelect: (ids: string[]) => void;
  /** Where each element that has a place is, each line, and how text is set, when that changes. */
  onPlaces?: (
    places: Map<string, Spot>,
    lines: Map<string, [number, number][]>,
    looks: Record<string, Look>,
  ) => void;
  /** The person is writing a long text, or is done with it. Give the same one each time. */
  onType?: (typing: boolean) => void;
  /** Whether the person is typing in an element or moving one. Give the same one each time. */
  onDoing?: (doing: Doing) => void;
  /** Elements to select from outside, such as a comment's; a new object each time it is asked. */
  focus?: Focus;
  /**
   * Words the person had picked in the text when they left it, for a comment on them; null once
   * they press on the slide again.
   */
  onQuote?: (quote: { element: string; text: string } | null) => void;
  /** Files dropped on the slide: where, and on which placeholder, if on one. */
  onPictures?: (dropped: DataTransfer, at: Point, fills?: string) => void;
  /** The person asked for what is inside an element that holds no words: a table's cell, if on one. */
  onOpen?: (id: string, cell?: At) => void;
  /** The person typed over a label of a diagram, which said `was`. */
  onLabel?: (element: string, label: string, text: string, was: string) => void;
  /** Words typed in an element that cannot be written now, as the engine is away. */
  onWords?: (element: string, text: string, cell?: At) => void;
  /** The part of the selected diagram that is picked, or null. Give the same one each time. */
  onPart?: (part: Part | null) => void;
  /** The elements Claude is working on here; none of them for the slide as a whole. */
  claude?: string[];
  /** The open comments on this slide. */
  marks?: Mark[];
  /** The person pressed the mark of a comment. */
  onMark?: (thread: string) => void;
  /** What a right-click on that mark offers. */
  markMenu?: (thread: string) => MenuEntry[][];
  /** Say something to a screen reader. */
  onSpeak?: (words: string) => void;
}) {
  const hint = useId();
  const [drawn, setDrawn] = useState<Rendered | null>(null);
  const [accent, paper] = useMemo(() => {
    const { colors } = model.theme();
    const of = (name: string) => colors.find(([token]) => token === name)?.[1];
    return [of('accent') ?? 'currentColor', of('background') ?? '#fff'];
  }, [model]);
  const [selected, setSelected] = useState<string[]>([]);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [pull, setPull] = useState<Pull | null>(null);
  const [typing, setTyping] = useState<{
    id: string;
    text: string;
    all?: boolean;
    /** What an empty box asks for, until something is typed. */
    hint?: string;
    /** The label of a diagram, when it is one. */
    label?: string;
    /** The cell of a table, when it is one. */
    cell?: At;
    /** The step of undo that takes all of it back. */
    step?: string;
  } | null>(null);
  /** The picked part of the one selected diagram. */
  const [part, setPart] = useState<string | null>(null);
  const typingId = typing && !typing.label ? typing.id : undefined;
  const typingCell = typing?.cell;
  const editor = useRef<HTMLDivElement>(null);
  /** What was selected when the keyboard last went past either end of the slide. */
  const left = useRef<string | null>(null);
  const overlay = useRef<HTMLDivElement>(null);
  /** What has the keys while the person is on the slide and not in a text. */
  const catcher = useRef<HTMLDivElement>(null);
  /** An input method is at work on words that have no field yet. */
  const [composing, setComposing] = useState(false);
  /** Letters typed on a slide before it was drawn. */
  const early = useRef('');
  // Elements written by key nudges that the slide has not caught up with, so quick presses add up.
  const pending = useRef(new Map<string, Element>());
  /** The places between boxes that what is dragged can go in. */
  const drops = useRef<Drop[]>([]);
  /** Where the finger was last that moves the view. */
  const panned = useRef<Point | null>(null);
  /** What the mouse is over, which a press would select. */
  const [hovered, setHovered] = useState<string | null>(null);
  /** Set once a retype is saved or cancelled, so the blur that follows does nothing. */
  const settled = useRef(false);

  useEffect(() => {
    if (!typing) onType?.(false);
  }, [typing, onType]);
  const doing = typing ? 'typing' : drag?.delta || pull?.to ? 'moving' : null;
  useLayoutEffect(() => onDoing?.(doing), [doing, onDoing]);
  // A new slide starts with nothing selected; elements that went away drop out of the selection.
  useEffect(() => {
    setSelected([]);
    early.current = '';
  }, [slide.id]);
  useEffect(() => {
    setSelected((s) => s.filter((id) => partOf(slide, id)?.id === id));
  }, [slide]);
  // At once, so a key pressed right after a click acts on what the click selected.
  useLayoutEffect(() => onSelect(selected), [selected, onSelect]);
  useEffect(() => {
    if (!focus || handled.has(focus)) return;
    handled.add(focus);
    const ids = focus.ids.filter((id) => partOf(slide, id)?.id === id);
    setSelected(ids);
    setPart(focus.part ?? null);
    if (focus.then) editor.current?.focus({ preventScroll: true });
    if (focus.then === 'type' && !type(ids[0], true) && ids[0]) typeCell(ids[0]);
    // Only a new request selects; the slide changing under it does not.
  }, [focus]);
  // Writes land in the local document at once, so any newer slide already holds every nudge (or
  // a later change from someone else); start the next nudge from it.
  useEffect(() => pending.current.clear(), [slide]);

  /** Everything that is picked on its own, and the boxes that show, which a press finds first. */
  const all = useMemo(() => parts(slide.elements), [slide]);
  const cards = useMemo(
    () => new Set(drawn?.items.flatMap((i) => (i.card ? [i.id] : []))),
    [drawn],
  );
  /** The boxes that only put others in their places, which are not to be seen. */
  const bare = useMemo(
    () => new Set(drawn?.items.flatMap((i) => (i.holds && !i.card ? [i.id] : []))),
    [drawn],
  );
  const boxes = useMemo(
    () => (drawn ? boxesOn(slide, drawn) : new Map<string, Box>()),
    [drawn, slide],
  );

  /** A text with the facts it cites filled in. */
  const said = (text: string) => model.say([text], sources.knownFacts())[0]!;

  /** How the words will be set that empty boxes wait for. */
  const waiting = useRef((_: Slide): Record<string, Look> => ({}));
  /** The place each table was given: its rows may take less or more, and moving it keeps this. */
  const places = useMemo(() => {
    const out = new Map(boxes);
    for (const { id, place } of drawn?.items ?? []) if (place) out.set(id, place);
    return out;
  }, [drawn, boxes]);

  useEffect(() => {
    const lines = new Set(all.filter((e) => e.type === 'connector').map((e) => e.id));
    const grids = drawn?.items.flatMap((i) => (i.order === 'grid' ? [i.id] : [])) ?? [];
    const spots = [...places].filter(([id]) => !lines.has(id));
    onPlaces?.(
      new Map(
        spots.map(([id, place]) => [
          id,
          { place, drawn: boxes.get(id)!, ...(grids.includes(id) ? { grid: true } : {}) },
        ]),
      ),
      new Map(Object.entries(drawn?.lines ?? {})),
      { ...drawn?.looks, ...waiting.current(slide) },
    );
  }, [drawn, boxes, places, slide, onPlaces]);

  /** The one selected diagram as it is drawn, and its picked part. */
  const diagram = drawn?.items.find(
    (i) => selected.length === 1 && i.id === selected[0] && i.parts,
  );
  const picked = diagram?.parts?.find((p) => p.id === part);
  const [pickedId, pickedName] = [picked?.id, picked?.text];
  useLayoutEffect(
    () => onPart?.(pickedId ? { id: pickedId, name: pickedName! } : null),
    [pickedId, pickedName, onPart],
  );
  useEffect(() => {
    if (part && drawn && !picked) setPart(null);
  }, [part, drawn, picked]);

  const zones = useMemo(() => {
    const zones = model.zones(slide.layout).map((z) => z.rect);
    return zones.length === 0 && drawn ? [drawn.room] : zones;
  }, [model, slide.layout, drawn]);

  /** Whether an element is a line, which has ends rather than a box to resize. */
  const isLine = (id: string) => findElement(slide.elements, id)?.type === 'connector';

  const inches = useCallback((e: PointerEvent | { clientX: number; clientY: number }) => {
    const r = overlay.current!.getBoundingClientRect();
    return {
      x: ((e.clientX - r.left) / r.width) * PAGE_W,
      y: ((e.clientY - r.top) / r.height) * PAGE_H,
    };
  }, []);

  /** The topmost element under a point, or the topmost `solid` one, which no line is. */
  const hit = (p: Point, solid?: (e: Element) => boolean): string | null => {
    if (!drawn) return null;
    for (let i = drawn.items.length - 1; i >= 0; i--) {
      const { rect, id, points } = drawn.items[i]!;
      if (bare.has(id) && (solid || !selected.includes(id))) continue;
      if (points) {
        if (!solid && distance(p, points) <= REACH) return id;
      } else if (
        p.x >= rect.x &&
        p.x <= rect.x + rect.w &&
        p.y >= rect.y &&
        p.y <= rect.y + rect.h
      ) {
        const top = partOf(slide, elementOf(id));
        if (top && (!solid || solid(top))) return top.id;
      }
    }
    return null;
  };

  /** What a press at a point can pick, from the outer box that shows to what is under the pointer. */
  const wayAt = (p: Point): string[] => {
    const id = hit(p);
    const way = id ? wayTo(slide, id) : [];
    // A box moved out of its card stands on its own: a press on it does not mean the card.
    return way
      .slice(Math.max(0, way.findLastIndex(movedTo)))
      .filter((e) => e.id === id || movedTo(e) || cards.has(e.id) || selected.includes(e.id))
      .map((e) => e.id);
  };
  /**
   * Which of those a press picks: the one that is picked already, or else the outer one that does not
   * hold it, so that a press goes in a step at a time and on beside it.
   */
  const pick = (p: Point): string | null => {
    const way = wayAt(p);
    const held = way.find((id) => selected.includes(id));
    if (held) return held;
    const around = new Set(
      selected.flatMap((id) => wayTo(slide, id).slice(0, -1)).map((e) => e.id),
    );
    return way.find((id) => !around.has(id)) ?? way.at(-1) ?? null;
  };

  /** The topmost element drawn at a point inside a group. */
  const innerAt = (group: string, p: Point, solid = false): string | undefined => {
    const at = { ...p, w: 0, h: 0 };
    const item = drawn?.inside[group]?.findLast((i) =>
      i.points ? !solid && distance(p, i.points) <= REACH : holds(i.rect, at),
    );
    return item && elementOf(item.id);
  };

  /** Where an element is drawn, inside a group too. */
  const innerBox = (id: string): Box | null => {
    const own = boxes.get(id);
    if (own) return own;
    const group = partOf(slide, id)?.id;
    const items = (group && drawn?.inside[group]) || [];
    return around(items.filter((i) => elementOf(i.id) === id).map((i) => i.rect));
  };

  /** An element as it is drawn, inside a group too. */
  const itemOf = (id: string) =>
    [...(drawn?.items ?? []), ...Object.values(drawn?.inside ?? {}).flat()].find(
      (i) => i.id === id,
    );

  /** The cell of a table under a point. */
  const cellAt = (id: string, p: Point): At | undefined => {
    const item = itemOf(id);
    if (!item?.rows || !item.columns) return undefined;
    // One that takes several places is all of them.
    const over = item.cells?.find((c) => holds(c.rect, { ...p, w: 0, h: 0 }));
    if (over) return { row: over.row, column: over.column };
    const nth = (sizes: number[], from: number) => {
      let end = 0;
      const n = sizes.findIndex((size) => from < (end += size));
      return n < 0 ? sizes.length - 1 : n;
    };
    return { row: nth(item.rows, p.y - item.rect.y), column: nth(item.columns, p.x - item.rect.x) };
  };

  /** Where a cell is drawn, and how its words are set there. */
  const cellSpot = (id: string, { row, column }: At): { box: Box; look: Look } | undefined => {
    const item = itemOf(id);
    const own = item?.cells?.find((c) => c.row === row && c.column === column);
    if (own) return { box: own.rect, look: own.look };
    const look = drawn?.looks[id];
    if (!look || !item?.rows?.[row] || !item.columns?.[column]) return undefined;
    const upTo = (sizes: number[], n: number) => sizes.slice(0, n).reduce((a, b) => a + b, 0);
    const box = {
      x: item.rect.x + upTo(item.columns, column),
      y: item.rect.y + upTo(item.rows, row),
      w: item.columns[column],
      h: item.rows[row],
    };
    const heading = row === 0 && findElement(slide.elements, id)?.header !== false;
    return {
      box,
      look: {
        ...look,
        bold: look.bold || heading,
        align: item.aligns?.[column] ?? look.align,
        anchor: heading ? 'bottom' : 'top',
        frame: {
          x: box.x + CELL_X,
          y: box.y + CELL_Y,
          w: Math.max(0, box.w - 2 * CELL_X),
          h: Math.max(0, box.h - 2 * CELL_Y),
        },
      },
    };
  };

  /** An element as the deck has it now, which a write made just before is in already. */
  const elementNow = (id: string): Element | undefined => {
    const [top] = wayTo(slide, id);
    const text = top && doc.getMap('elements').get(`${slide.id}/${top.id}`);
    return typeof text === 'string' ? findElement([JSON.parse(text) as Element], id) : undefined;
  };

  const write = (next: (Element | null)[], tag?: string) => {
    const changed = next.filter((e) => e !== null);
    if (changed.length === 0) return;
    const ids = changed.map((e) => e.id);
    setElements(doc, slide.id, [...changed, ...keepNeighbours(slide, ids, places)], tag);
  };

  const begin = (e: PointerEvent<HTMLDivElement>, corner: Corner | null) => {
    if (e.button !== 0 || !editable) return;
    besideCell.current = typingCell && !corner && !e.shiftKey ? typing!.id : null;
    // A press on something else keeps the words being typed, and goes on there.
    if (typing) flushSync(() => (document.activeElement as HTMLElement | null)?.blur());
    left.current = null;
    onQuote?.(null);
    // A field in a panel saves for the element it is about before another one is selected.
    const field = document.activeElement;
    if (field instanceof HTMLElement && !editor.current?.contains(field)) field.blur();
    // Words picked elsewhere on the page are done with, so copying is about the slide again.
    getSelection()?.removeAllRanges();
    const p = inches(e);
    let ids = selected;
    let pressed: string | null = null;
    let again = false;
    if (!corner) {
      const deep = e.ctrlKey || e.metaKey;
      const id = deep && !wayAt(p).some((x) => selected.includes(x)) ? hit(p) : pick(p);
      pressed = id;
      if (!id) {
        setSelected([]);
        // A finger beside everything moves a slide that is larger than the window.
        if (e.pointerType === 'touch') {
          overlay.current!.setPointerCapture(e.pointerId);
          panned.current = { x: e.clientX, y: e.clientY };
        }
        return;
      }
      if (e.shiftKey) {
        // What holds it, or what it holds, is not picked beside it.
        const kin = new Set([
          ...wayTo(slide, id).map((x) => x.id),
          ...within([findElement(slide.elements, id)!]),
        ]);
        const others = selected.filter((x) => !kin.has(x));
        ids = selected.includes(id) ? others : [...others, id];
        setSelected(ids);
        return;
      }
      again = selected.includes(id);
      if (!again) {
        ids = [id];
        setPart(null);
      }
      setSelected(ids);
    }
    const start = new Map<string, Box>();
    for (const id of ids) {
      // A picture is resized from where it is drawn, not from the box around it.
      const e = findElement(slide.elements, id);
      // A panel field may just have given it a box that is not drawn yet.
      const now = elementNow(id);
      const given = now && placeOf(now);
      const box = same(given, e && placeOf(e))
        ? (corner && e?.type === 'image' ? boxes : places).get(id)
        : given;
      if (box) start.set(id, box);
    }
    // Several are resized by the box around what is drawn of them.
    const boxed = [...start.keys()].filter((id) => !isLine(id)).map((id) => boxes.get(id)!);
    const box = corner && ids.length > 1 && around(boxed);
    const whole = box ? { box, least: leastAround(box, boxed, LEAST) } : undefined;
    overlay.current!.setPointerCapture(e.pointerId);
    setDrag({
      from: p,
      start,
      corner,
      whole,
      delta: null,
      free: false,
      guides: [],
      pressed,
      again,
    });
    e.stopPropagation();
  };

  /** Where a drag by `d` settles. With Control or Command held it goes exactly where it is put. */
  const settle = (drag: Drag, d: Point, free: boolean) => {
    const { corner } = drag;
    // What is drawn lines up; a table may be shorter than the place it was given. A line follows
    // what it joins, so only its free ends count, and only when nothing else is moved.
    const solid = [...drag.start].filter(([id]) => !isLine(id));
    const drawnAt = solid.length
      ? solid.map(([id, place]) => (corner ? place : (boxes.get(id) ?? place)))
      : all.filter((e) => drag.start.has(e.id)).flatMap(freeEnds);
    const box = drag.whole?.box ?? around(drawnAt);
    const only = !drag.whole && all.find((x) => drag.start.has(x.id));
    // A picture keeps its shape, so its size follows one side and cannot meet two lines.
    if (free || !box || (corner && only && keepsShape(only))) return { delta: d, guides: [] };
    const own = new Set(all.filter((e) => drag.start.has(e.id)).flatMap((e) => within([e])));
    const others = [...boxes].filter(([id]) => !own.has(id) && !bare.has(id) && !isLine(id));
    const near = { others: others.map(([, b]) => b), zones };
    const reach = (SETTLE_PX / overlay.current!.clientWidth) * PAGE_W;
    if (!corner) return settleMove(box, d, near, reach);
    const sides = { left: corner.includes('w'), top: corner.includes('n') };
    const on = pullsOn(corner);
    const { delta, guides } = settleResize(box, d, sides, near, reach);
    return {
      delta: { x: on.x ? delta.x : 0, y: on.y ? delta.y : 0 },
      guides: guides.filter((g) => on[g.axis]),
    };
  };

  /** The topmost thing drawn at a point that this end of a line can follow, inside groups too. */
  const joinAt = (line: Element, side: Side, p: Point): string | undefined => {
    // An empty box shows only while editing, and most of a text's place can be free of words.
    const id = hit(p, (e) => {
      if (isHint(e)) return false;
      const words = e.type === 'text' ? wordsPlace(e.id) : undefined;
      return !words || holds(grown(words, REACH), { ...p, w: 0, h: 0 });
    });
    const e = id ? (findElement(slide.elements, innerAt(id, p, true) ?? id) ?? null) : null;
    return e && canJoin(line, side, e) ? e.id : undefined;
  };

  const beginPull = (e: PointerEvent<HTMLElement>, line: Element, side: Side) => {
    const points = drawn?.lines[line.id];
    if (e.button !== 0 || typing || !editable || !points) return;
    e.stopPropagation();
    const [x, y] = points[side === 'from' ? points.length - 1 : 0]!;
    overlay.current!.setPointerCapture(e.pointerId);
    setPull({ line, side, opposite: { x, y }, from: inches(e), to: null });
  };

  /** With Control or Command held, an end goes exactly where it is put and follows nothing. */
  const movePull = (e: PointerEvent<HTMLDivElement>, pull: Pull) => {
    const p = inches(e);
    const inch = overlay.current!.clientWidth / PAGE_W;
    if (!pull.to && Math.hypot(p.x - pull.from.x, p.y - pull.from.y) * inch < starts(e)) return;
    const free = e.ctrlKey || e.metaKey;
    const at = free ? undefined : joinAt(pull.line, pull.side, p);
    setPull({ ...pull, to: at ?? restAt(p, pull.opposite, SETTLE_PX / inch, free) });
  };

  const endPull = ({ line, side, to }: Pull) => {
    // The newest line: someone else may have changed it meanwhile.
    const now = findElement(slide.elements, line.id);
    if (now && to && !(typeof to === 'string' && followed(now, side) === to))
      write([ended(now, side, to)]);
    setPull(null);
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const from = panned.current;
    if (from && e.pointerType === 'touch') {
      const view = overlay.current!.closest('.dk-stage');
      view?.scrollBy(from.x - e.clientX, from.y - e.clientY);
      panned.current = { x: e.clientX, y: e.clientY };
      return;
    }
    if (pull) return movePull(e, pull);
    if (!drag) {
      if (e.pointerType === 'mouse') setHovered(editable && !typing ? pick(inches(e)) : null);
      return;
    }
    const p = inches(e);
    const on = drag.corner ? pullsOn(drag.corner) : { x: true, y: true };
    const d = { x: on.x ? p.x - drag.from.x : 0, y: on.y ? p.y - drag.from.y : 0 };
    const px = (Math.hypot(d.x, d.y) / PAGE_W) * overlay.current!.clientWidth;
    if (!drag.delta && px < starts(e)) return;
    if (!drag.delta) {
      // One box can go between two others.
      const [id] = drag.start.keys();
      const one = id && !drag.corner && drag.start.size === 1 && findElement(slide.elements, id);
      const goes = one && one.type !== 'connector' && one.type !== 'placeholder';
      drops.current = goes && drawn ? rowsOn(slide, drawn, one) : [];
    }
    const free = e.ctrlKey || e.metaKey;
    const reach = (SETTLE_PX / overlay.current!.clientWidth) * PAGE_W;
    const drop = free ? undefined : dropAt(drops.current, p, reach);
    setDrag({ ...drag, free, ...settle(drag, d, free), drop, ...(drop ? { guides: [] } : {}) });
  };

  const end = (e: PointerEvent<HTMLDivElement>) => {
    panned.current = null;
    if (pull) return endPull(pull);
    if (drag?.delta && drag.drop) {
      const { into, before } = drag.drop;
      for (const id of drag.start.keys()) writeSlide(doc, rowed(slide, id, into, before));
    } else if (drag?.delta) {
      const { start, delta, corner, free, whole } = drag;
      write(
        [...start].map(([id, place]) => {
          const e = findElement(slide.elements, id);
          return e ? shifted(e, place, delta, corner, free, whole) : null;
        }),
      );
    } else if (drag?.pressed && pressedCell(drag)) {
      // On from one cell to another.
    } else if (drag?.pressed && selected.length > 1) {
      setSelected([drag.pressed]);
    } else if (drag?.pressed && drag.again && diagram) {
      // A second press on a diagram picks the part under it; one beside every part picks none.
      setPart(under(diagram.parts!, drag.from)?.id ?? null);
    } else if (drag?.pressed && drag.again) {
      // A second press goes one box further in, or with Control or Command held all the way.
      const way = wayAt(drag.from);
      const next = e.ctrlKey || e.metaKey ? way.at(-1) : way[way.indexOf(drag.pressed) + 1];
      if (next) setSelected([next]);
    }
    setDrag(null);
  };

  /** Open the words of an element for typing, with all of them picked or none. */
  const type = (id: string | null | undefined, all = false): boolean => {
    const el = id ? findElement(slide.elements, id) : undefined;
    const text = wordsOf(el);
    if (!editable || !id || text === null) return false;
    settled.current = false;
    // Inside a group, the group stays what is selected.
    setSelected([partOf(slide, id)!.id]);
    // What a placeholder says is a hint, so the words typed do not join it.
    const waits = el!.type === 'placeholder';
    const step = typingStep();
    // Where the picture of the layout has points, the words begin as one.
    const points = waits && forPoints(slide.layout, String(el!.zone), model.zones(slide.layout));
    const first = points ? '- ' : '';
    setTyping(waits ? { id, text: first, hint: text, step } : { id, text, all, step });
    return true;
  };

  /** The rows and columns of the table being typed in, so the words stay with theirs. */
  const cellNames = useRef<TableNames>({ rows: NO_KEYS, columns: NO_KEYS });
  /** The table whose cell was being typed in as another part of the slide was pressed. */
  const besideCell = useRef<string | null>(null);

  /** Open a cell of a table for typing. */
  const typeCell = (id: string, cell: At = { row: 0, column: 0 }, all = false): boolean => {
    const table = findElement(slide.elements, id);
    if (!editable || table?.type !== 'table') return false;
    const text = rowsIn(table)[cell.row]?.[cell.column];
    if (text === undefined) return false;
    cellNames.current = namesOf(table);
    // What was picked in the cell before is not what a comment is about now.
    onQuote?.(null);
    setSelected([partOf(slide, id)!.id]);
    setPart(null);
    setTyping({ id, text: textOfCell(text), cell, all, step: typingStep() });
    return true;
  };
  /** Open what is inside an element that holds no words of its own. */
  const openInside = (id: string, cell?: At, all = false) => {
    if (!typeCell(id, cell, all)) onOpen?.(id, cell);
  };
  /** A press on another cell of the table that was being typed in goes on there. */
  const pressedCell = ({ from }: Drag): boolean => {
    const id = besideCell.current;
    if (!id) return false;
    const on = hit(from);
    if (on !== id && !(on && innerAt(on, from) === id)) return false;
    return typeCell(id, cellAt(id, from));
  };
  // The words stay with their row and column as Claude changes the ones around them.
  useLayoutEffect(() => {
    if (!typingId || !typingCell) return;
    const table = findElement(slide.elements, typingId);
    if (table?.type !== 'table') return setTyping(null);
    const was = cellNames.current;
    cellNames.current = namesOf(table, was);
    const at = movedCell(typingCell, was, cellNames.current);
    if (!at) setTyping(null);
    else if (!same(at, typingCell)) setTyping((now) => now && { ...now, cell: at });
  }, [slide]);
  /** Write a table in its place, on its own or in a group. */
  const writeTable = (table: Element) => {
    setElements(doc, slide.id, [withInner(partOf(slide, table.id)!, table)]);
  };
  /** Go on from a cell to the next one, or the one before; false past either end. */
  const nextCell = (id: string, { row, column }: At, back: boolean): boolean => {
    const table = elementNow(id);
    if (!editable || !table) return false;
    const rows = rowsIn(table);
    const width = rows[0]?.length ?? 1;
    const n = row * width + column + (back ? -1 : 1);
    if (n < 0) return false;
    const to = { row: Math.floor(n / width), column: n % width };
    if (to.row === rows.length) {
      // Past the last cell is a new row, unless the last is still empty.
      if (rows[row]!.every((cell) => textOfCell(cell).trim() === '')) return false;
      const next = added(table, 'row', to.row);
      writeTable(next);
      cellNames.current = namesOf(next);
      // What is typed before the new cell is drawn waits for it there.
      editor.current?.focus({ preventScroll: true });
      setTyping({ id, text: '', cell: to, step: typingStep() });
      return true;
    }
    return typeCell(id, to, true);
  };

  /** Open a label of a diagram for typing, and pick the part it is in. */
  const typeLabel = (id: string, label: Spotted | undefined): boolean => {
    if (!editable || !label) return false;
    const at = drawn?.items.find((i) => i.id === id);
    const middle = { x: label.rect.x + label.rect.w / 2, y: label.rect.y + label.rect.h / 2 };
    settled.current = false;
    setSelected([id]);
    setPart(under(at?.parts ?? [], middle)?.id ?? null);
    setTyping({ id, text: label.text, label: label.id, all: true });
    return true;
  };

  /** Take the words typed over a label of a diagram. */
  const commitLabel = (text: string) => {
    if (settled.current || !typing?.label) return;
    settled.current = true;
    const words = text.trim();
    if (words && words !== typing.text) onLabel?.(typing.id, typing.label, words, typing.text);
    setTyping(null);
  };

  /** Write the words typed in an element, while the person is still at it or at the end. */
  const keepText = (id: string, text: string) => {
    if (typing?.id === id && typing.cell) {
      if (!editable) return onWords?.(id, text, typing.cell);
      const now = withCell(slide, id, typing.cell, text);
      const was = saidIn(findElement(slide.elements, id), typing.cell);
      if (now && was !== text) setElements(doc, slide.id, [now], typing.step);
      return;
    }
    if (!editable) return onWords?.(id, text);
    const { hint, step } = typing?.id === id ? typing : {};
    const now = withWords(slide, id, text, hint);
    if (now && !same(now, partOf(slide, id))) setElements(doc, slide.id, [now], step);
  };

  /** Take the words typed in an element; null when they are as they were. */
  const commitText = (id: string, text: string | null) => {
    if (text !== null) keepText(id, text);
    // Unless the person has gone on to the words of another element.
    setTyping((now) => (now?.id === id ? null : now));
  };

  /** How the words of an element are set, also for one that has none yet, such as a placeholder. */
  const lookFor = (id: string): Look | undefined => {
    const now = drawn?.looks[id];
    if (now) return now;
    const el = findElement(slide.elements, id);
    if (!el) return undefined;
    try {
      const filled = { ...el, type: 'text', text: 'x' };
      const own = partOf(slide, id)!;
      const among = isFlowing(own) ? slide.elements : [own];
      const elements = among.map((e) => withInner(e, filled));
      const none = { rows: {}, modules: {}, pictures: {}, facts: null };
      const look = model.render({ ...slide, elements }, 1280, none, 'look').looks[id];
      // On its own it would have the whole zone; it is typed where it is, beside its neighbours.
      const frame = innerBox(id);
      return look && frame ? { ...look, frame } : look;
    } catch {
      return undefined;
    }
  };

  waiting.current = (slide) =>
    Object.fromEntries(
      parts(slide.elements)
        .filter((e) => e.type === 'placeholder' && boxes.has(e.id))
        .flatMap((e) => [[e.id, lookFor(e.id)] as const].filter(([, look]) => look)),
    ) as Record<string, Look>;

  /** What a group holds, however deep. */
  const innerOf = (group: string): Element[] =>
    within((findElement(slide.elements, group)?.children as Element[]) ?? []).map((id) =>
      findElement(slide.elements, id)!,
    );
  /**
   * What the keyboard goes through in a group: its words, then its charts and tables. An empty shape
   * is only a background, unless there is nothing else.
   */
  const stopsIn = (group: string): string[] => {
    const all = innerOf(group).filter((x) => innerBox(x.id));
    const holdsCells = (x: Element) => x.type === 'chart' || x.type === 'table';
    const cells = all.filter(holdsCells);
    const words = all.filter((x) => !holdsCells(x) && (wordsOf(x)?.trim() || x.id === typingId));
    const stops = [...words, ...cells];
    return (stops.length > 0 ? stops : all.filter((x) => wordsOf(x) !== null)).map((x) => x.id);
  };

  /** Select the next element of the slide, or the one before; none past either end. */
  const cycle = (back: boolean): boolean => {
    const order = all.filter((x) => boxes.has(x.id) && (!isBox(x) || cards.has(x.id)));
    // Back on the stage after the keyboard left it, the way through starts again.
    const again = left.current === selected.join(' ');
    left.current = null;
    const at = again ? -1 : order.findIndex((x) => x.id === (back ? selected[0] : selected.at(-1)));
    const next = at < 0 ? (back ? order.length - 1 : 0) : at + (back ? -1 : 1);
    const to = order[next];
    if (!to) {
      left.current = selected.join(' ');
      return false;
    }
    onQuote?.(null);
    setPart(null);
    setSelected([to.id]);
    onSpeak?.(`${aloud(to, said)}, ${next + 1} of ${order.length}`);
    return true;
  };

  /** The first box that waits for words and has a place in the layout: the title, if it does. */
  const firstHint = (): string | undefined => {
    const zones = model.zones(slide.layout).map((z) => z.name);
    return waitingBoxes(slide, zones)[0]?.id;
  };
  /** What letters typed now go into: what is selected, or that first box. */
  const typedInto = (): string | undefined => {
    if (selected.length === 0) return firstHint();
    const one = selected.length === 1 && !diagram ? selected[0] : undefined;
    return wordsOf(one ? findElement(slide.elements, one) : undefined) === null ? undefined : one;
  };
  /** Open it, if it is drawn. */
  const takeWords = (): boolean => {
    const id = typedInto();
    if (!id || !boxes.has(id)) return false;
    let open = false;
    // At once, so the field has the keys before the browser puts the letter in.
    flushSync(() => {
      open = type(id);
    });
    return open;
  };
  // An input method, a dictation or a picker of characters writes without a key of its own.
  const caught = (words: string) => {
    if (takeWords()) document.execCommand('insertText', false, words);
    else if (selected.length === 0 && editable && firstHint()) early.current += words;
  };
  /** Words an input method has settled, and what they are for. */
  const caughtWords = useRef({ id: '', words: '', timer: 0 });
  /** Take them out of where they were written. */
  const settledWords = () => {
    const { words, timer } = caughtWords.current;
    clearTimeout(timer);
    caughtWords.current.words = '';
    catcher.current!.replaceChildren();
    setComposing(false);
    return words;
  };
  const latest = useRef({ caught, settledWords });
  latest.current = { caught, settledWords };
  /** Go on in the field with the words that are settled. */
  const handOver = () => {
    const words = latest.current.settledWords();
    if (words) latest.current.caught(words);
  };
  useEffect(() => {
    const el = catcher.current!;
    const before = (e: InputEvent) => {
      if (e.isComposing) return;
      e.preventDefault();
      if (e.inputType === 'insertText' && e.data?.trim()) latest.current.caught(e.data);
    };
    el.addEventListener('beforeinput', before);
    return () => el.removeEventListener('beforeinput', before);
  }, []);
  useEffect(() => {
    if (!early.current) return;
    if (typingId) {
      // The cell of a row just added is not drawn yet.
      if (!document.activeElement?.matches('.dk-typing')) return;
      document.execCommand('insertText', false, early.current);
      early.current = '';
      return;
    }
    const first = firstHint();
    if (!first || selected.length > 0) early.current = '';
    else if (boxes.has(first)) type(first);
  }, [boxes, typingId, typing?.step]);

  /** Go around a slide larger than the window. */
  const scrollBy = (e: React.KeyboardEvent) => {
    const page = editor.current!.closest<HTMLElement>('.dk-stage');
    if (!page) return;
    const by = {
      ArrowLeft: [-SCROLL, 0],
      ArrowRight: [SCROLL, 0],
      ArrowUp: [0, -SCROLL],
      ArrowDown: [0, SCROLL],
    }[e.key];
    if (!by) return;
    e.preventDefault();
    page.scrollBy(by[0]!, by[1]!);
  };

  /** Everything on the slide with words to type in, in the order of the keyboard. */
  const wordStops = (): string[] =>
    all
      .filter((e) => boxes.has(e.id))
      .flatMap((e) => {
        if (e.type === 'group') return stopsIn(e.id);
        if (e.id === typingId) return [e.id];
        // A shape without words is only a background.
        return typeof e.text === 'string' && (e.type !== 'shape' || e.text.trim()) ? [e.id] : [];
      });

  const keys = (e: React.KeyboardEvent) => {
    if (typingCell && e.target === catcher.current && !e.ctrlKey && !e.metaKey && !e.altKey) {
      // The cell is not drawn yet: letters wait for it, and Tab does not leave the slide.
      if (e.key.length === 1) early.current += e.key;
      else if (e.key !== 'Tab') return;
      return e.preventDefault();
    }
    if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
    // Keys an input method took, which are its own until it has the words.
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (caughtWords.current.words && e.key !== 'Shift') {
      handOver();
      // A letter goes on after them.
      if (e.key.length > 1) e.preventDefault();
      return;
    }
    if (e.key === 'Tab') {
      // Past the last one, and before the first, the key goes on to the rest of the page.
      if (editable && cycle(e.shiftKey)) e.preventDefault();
      return;
    }
    if (selected.length === 0) {
      // With nothing picked, typing goes in the first box that waits for words: the title, if it does.
      const first = e.key.length === 1 && (e.key !== ' ' || early.current) && firstHint();
      if (!first || !editable) return scrollBy(e);
      if (takeWords()) return;
      // A slide just made is not drawn yet. The letters wait for it.
      early.current += e.key;
      e.preventDefault();
      return;
    }
    // A menu that has just opened closes with it before it has the keys itself.
    if (e.key === 'Escape' && e.defaultPrevented) return;
    if (!editable && e.key !== 'Escape') return;
    if (e.key === 'Enter') {
      if (selected.length !== 1) return;
      e.preventDefault();
      if (diagram) {
        // The first label of the picked part, or of the whole drawing.
        const inside = diagram.labels!.filter((l) => !picked || holds(picked.rect, l.rect));
        typeLabel(diagram.id, inside[0] ?? diagram.labels![0]);
      } else if (!type(selected[0])) {
        const inner = stopsIn(selected[0]!)[0] ?? selected[0]!;
        if (!type(inner, true)) openInside(inner, undefined, true);
      }
      return;
    }
    if (e.key.length === 1 && selected.length === 1 && !diagram) {
      // Typing on something with words goes on in them.
      takeWords();
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      const grids = drawn?.items.flatMap((i) => (i.order === 'grid' ? [i.id] : []));
      removeElements(doc, slide, selected, grids);
      setSelected([]);
    } else if (e.key === 'Escape') {
      const over = selected.length === 1 ? wayTo(slide, selected[0]!).at(-2) : undefined;
      if (part) setPart(null);
      else if (over) {
        // Out to the box around it, which a press passes by where it does not show.
        setSelected([over.id]);
        onSpeak?.(aloud(over, said));
      } else setSelected([]);
    } else if (e.key.startsWith('Arrow')) {
      const step = e.shiftKey ? 1 : 0.125;
      const d = {
        x: e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0,
        y: e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0,
      };
      const next: Element[] = [];
      for (const id of selected) {
        // The newest place: a nudge not drawn yet, the box the slide holds, or where it was drawn.
        const e = pending.current.get(id) ?? findElement(slide.elements, id);
        const after = e && shifted(e, placeOf(e) ?? places.get(id), d, null);
        if (after) next.push(after);
      }
      for (const e of next) pending.current.set(e.id, e);
      write(next, `nudge ${slide.id} ${selected.join(' ')}`);
    } else return;
    e.preventDefault();
  };

  /** A line's outline, with room to see it; while it is dragged, only its free ends move. */
  const shownLine = (id: string, box: Box): Box => {
    const e = findElement(slide.elements, id);
    const line = drawn?.items.find((i) => i.id === id)?.points;
    let outline = box;
    if (e && line && drag?.delta && drag.start.has(id)) {
      const { whole, corner, delta } = drag;
      const to = whole && resized(whole, delta, corner!);
      const after = to ? movedEnds(e, (at) => stretched(at, whole.box, to)) : movedLine(e, delta);
      const ends = [after?.from, after?.to].map((end, i) => {
        const at = end as { x?: number; y?: number } | undefined;
        const [x, y] = line[i === 0 ? 0 : line.length - 1]!;
        return { x: at?.x ?? x, y: at?.y ?? y, w: 0, h: 0 };
      });
      if (after) outline = around(ends)!;
    }
    const { x, y, w, h } = outline;
    return { x: x - REACH, y: y - REACH, w: w + 2 * REACH, h: h + 2 * REACH };
  };
  const shown = (id: string): Box | undefined => {
    const box = boxes.get(id);
    if (!box || isLine(id)) return box && shownLine(id, box);
    if (!drag?.delta || !drag.start.has(id)) return box;
    const e = findElement(slide.elements, id);
    if (drag.whole)
      return stretched(box, drag.whole.box, resized(drag.whole, drag.delta, drag.corner!));
    return moved(box, drag.delta, drag.corner, keepsShape(e), drag.free);
  };
  // What has the keys, for a screen reader: the slide, or what is picked on it.
  const chosen = selected.flatMap((id) => findElement(slide.elements, id) ?? []);
  let named = `${label}, editable`;
  if (chosen.length === 1) named = `${aloud(chosen[0]!, said)}, on ${label}`;
  if (chosen.length > 1) named = `${chosen.length} things selected on ${label}`;
  const pct = (b: Box) => ({
    left: `${(b.x / PAGE_W) * 100}%`,
    top: `${(b.y / PAGE_H) * 100}%`,
    width: `${(b.w / PAGE_W) * 100}%`,
    height: `${(b.h / PAGE_H) * 100}%`,
  });
  // While something is dragged the slide is laid out with it where it would land, so its words wrap
  // and lines follow as they will once it is dropped.
  const delta = drag?.delta;
  const pulledTo = pull && JSON.stringify(pull.to);
  const preview = useMemo(() => {
    if (pull?.to) {
      const line = ended(pull.line, pull.side, pull.to);
      return { ...slide, elements: slide.elements.map((e) => withInner(e, line)) };
    }
    if (!drag || !delta) return slide;
    const next = [...drag.start].flatMap(([id, place]) => {
      const e = findElement(slide.elements, id);
      return (e && shifted(e, place, delta, drag.corner, drag.free, drag.whole)) ?? [];
    });
    next.push(...keepNeighbours(slide, [...drag.start.keys()], places));
    let { elements } = slide;
    for (const now of next) elements = elements.map((e) => withInner(e, now));
    return { ...slide, elements };
    // Only a new place draws it again.
  }, [slide, delta?.x, delta?.y, pulledTo]);
  const typed =
    typing?.label !== undefined
      ? drawn?.items.find((i) => i.id === typing.id)?.labels?.find((l) => l.id === typing.label)
      : undefined;
  // Until rows that came or went around it are drawn, the field stays where it was: taken away and
  // opened again it would lose what is typed.
  const lastSpot = useRef<{ step?: string; spot?: ReturnType<typeof cellSpot> }>({});
  const spot =
    typingId && typingCell
      ? (cellSpot(typingId, typingCell) ??
        (lastSpot.current.step === typing!.step ? lastSpot.current.spot : undefined))
      : undefined;
  useLayoutEffect(() => {
    lastSpot.current = { step: typing?.step, spot };
  });
  const typingBox = typed
    ? roomFor(typed)
    : typingCell
      ? spot?.box
      : typing
        ? (boxes.get(typing.id) ?? innerBox(typing.id))
        : undefined;

  const wordsLook = useMemo(
    () => (typingId && !typingCell ? lookFor(typingId) : undefined),
    [typingId, typingCell, drawn],
  );
  const typingLook = typingCell ? spot?.look : wordsLook;
  // What is typed takes the place of what is drawn, which shows again once it is done.
  useLayoutEffect(() => {
    if (!typingId) return;
    const at = `.dk-slide g[data-id="${CSS.escape(typingId)}"]`;
    const waits = findElement(slide.elements, typingId)?.type === 'placeholder';
    const all = [...editor.current!.querySelectorAll<SVGElement>(waits ? at : `${at} text`)];
    // Of a table, only what is in the cell.
    const words = spot
      ? all.filter((word) => {
          const r = word.getBoundingClientRect();
          const middle = inches({ clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 });
          return holds(spot.box, { ...middle, w: 0, h: 0 });
        })
      : all;
    for (const w of words) w.style.visibility = 'hidden';
    return () => {
      for (const w of words) w.style.visibility = '';
    };
  }, [typingId, typingCell, drawn]);

  /** Where an input method shows its choices: at what it writes in. */
  const catchesFor = typedInto() ?? '';
  const catches = boxes.get(catchesFor || (selected[0] ?? ''));
  /** Words on their way look as they will in the box, on the colour of the slide. */
  const composingLook = (): CSSProperties | undefined => {
    const look = catchesFor ? lookFor(catchesFor) : undefined;
    return look && { ...lettering(look), height: 'auto', background: paper };
  };

  /** Around several things that have a size, to resize them together. */
  const solid = selected.length > 1 && editable ? selected.filter((id) => !isLine(id)) : [];
  const several = solid.length > 1 ? around(solid.flatMap((id) => shown(id) ?? [])) : null;

  const only = selected.length === 1 ? findElement(slide.elements, selected[0]!) : undefined;
  // The ends of the one selected line, to pull elsewhere; the one being pulled is under the pointer.
  const line =
    only?.type === 'connector' && editable && !drag?.delta ? drawn?.lines[only.id] : undefined;
  const ends =
    line &&
    SIDES.map((side) => ({ side, at: side === 'from' ? line[0]! : line.at(-1)! })).filter(
      ({ side }) => !pull?.to || side !== pull.side,
    );
  const onto = typeof pull?.to === 'string' ? (boxes.get(pull.to) ?? innerBox(pull.to)) : undefined;

  return (
    <div
      ref={editor}
      className="dk-editor"
      tabIndex={-1}
      onKeyDown={keys}
      onFocus={(e) => {
        const [el, keys] = [e.currentTarget, catcher.current!];
        // The part inside takes over the keys, and the ring stays with the slide: it shows for the
        // keyboard and not for a press, which a field that can be typed in does not tell apart.
        if (e.target === el) {
          el.toggleAttribute('data-ring', el.matches(':focus-visible'));
          keys.focus({ preventScroll: true });
        } else if (e.target === keys && e.relatedTarget && e.relatedTarget !== el)
          el.setAttribute('data-ring', '');
      }}
    >
      <p id={hint} hidden>
        Tab goes through what is on the slide. Arrows move it, Enter changes its words, and Delete
        removes it.
      </p>
      <SlideView
        model={model}
        sources={sources}
        slide={preview}
        width={1280}
        label={label}
        onRendered={preview === slide ? setDrawn : undefined}
      />
      <div
        ref={overlay}
        className="dk-overlay"
        data-over={
          (!drag && hovered && (selected.includes(hovered) ? 'picked' : 'other')) || undefined
        }
        onPointerLeave={() => setHovered(null)}
        onContextMenu={(e) => {
          // The menu is about what is under the pointer; the words being typed have the browser's.
          if (typing) return e.stopPropagation();
          setDrag(null);
          // From the keyboard it is about what is selected.
          if (e.target === catcher.current) return;
          const id = pick(inches(e));
          if (id && selected.includes(id)) return;
          onQuote?.(null);
          setPart(null);
          setSelected(id ? [id] : []);
        }}
        onPointerDown={(e) => begin(e, null)}
        onPointerMove={move}
        onPointerUp={end}
        onPointerCancel={() => {
          panned.current = null;
          setDrag(null);
          setPull(null);
        }}
        onDoubleClick={(e) => {
          const p = inches(e);
          const id = hit(p);
          const labels = drawn?.items.find((i) => i.id === id)?.labels;
          if (id && labels) typeLabel(id, under(labels, p, LABEL_REACH));
          else if (id && !type(id)) {
            const inner = innerAt(id, p) ?? (cards.has(id) ? (stopsIn(id)[0] ?? id) : id);
            if (!type(inner)) openInside(inner, cellAt(inner, p));
          }
        }}
        onDrop={(e) => {
          // Words dragged into the text being typed are the field's own.
          if (!e.dataTransfer.types.includes('Files')) return;
          e.preventDefault();
          const over = findElement(slide.elements, hit(inches(e)) ?? '');
          onPictures?.(e.dataTransfer, inches(e), isGap(over) ? over?.id : undefined);
        }}
      >
        <div
          ref={catcher}
          className="dk-catch"
          data-canvas-keys
          // An input method only writes where words can be typed.
          contentEditable
          suppressContentEditableWarning
          inputMode="none"
          spellCheck={false}
          role="application"
          aria-label={named}
          aria-describedby={hint}
          data-composing={(composing && catchesFor) || undefined}
          style={{ ...(catches && pct(catches)), ...(composing && composingLook()) }}
          onCompositionStart={() => {
            const held = caughtWords.current;
            clearTimeout(held.timer);
            if (!held.words) held.id = catchesFor;
            setComposing(true);
          }}
          onCompositionEnd={(e) => {
            // Moving to the field on the way would end what is being composed, and in Korean the next
            // syllable begins with the key that settles this one. So it waits for a pause.
            const held = caughtWords.current;
            held.words += e.data;
            held.timer = window.setTimeout(handOver, PAUSE);
          }}
          onBlur={() => {
            // The person went on elsewhere: the words go where they were meant for.
            const { id } = caughtWords.current;
            const words = settledWords();
            const el = words && findElement(slide.elements, id);
            if (el) commitText(id, (el.type === 'placeholder' ? '' : (wordsOf(el) ?? '')) + words);
          }}
        />
        {claude &&
          (claude.length > 0 ? claude : [null]).map((id) => {
            const b = id === null ? { x: 0, y: 0, w: PAGE_W, h: PAGE_H } : shown(id);
            return b && <div key={`claude ${id}`} className="dk-claude" style={pct(b)} />;
          })}
        {!typing && !pull?.to && (
          <Marks
            marks={drawn ? marks : []}
            slide={slide}
            boxOf={shown}
            onMark={onMark}
            menuOf={markMenu}
          />
        )}
        {hovered &&
          !drag &&
          !pull &&
          !typing &&
          !selected.includes(hovered) &&
          boxes.has(hovered) && <div className="dk-hover" style={pct(shown(hovered)!)} />}
        {selected.map((id) => {
          const b = shown(id);
          // The field the text is typed in has an outline of its own.
          if (!b || (typing?.id === id && !typingCell) || pull?.to) return null;
          return (
            <div key={id} className="dk-selection" data-element={id} style={pct(b)}>
              {selected.length === 1 &&
                !typing &&
                !isLine(id) &&
                // A picture keeps its shape, so it has no one side to pull.
                (keepsShape(findElement(slide.elements, id))
                  ? CORNERS
                  : [...EDGES, ...CORNERS]
                ).map((c) => (
                  <span
                    key={c}
                    className={`dk-handle dk-handle-${c}`}
                    data-corner={c}
                    onPointerDown={(e) => begin(e as PointerEvent<HTMLDivElement>, c)}
                  />
                ))}
            </div>
          );
        })}
        {several && (
          <div className="dk-several" style={pct(several)}>
            {[...EDGES, ...CORNERS].map((c) => (
              <span
                key={c}
                className={`dk-handle dk-handle-${c}`}
                data-corner={c}
                onPointerDown={(e) => begin(e as PointerEvent<HTMLDivElement>, c)}
              />
            ))}
          </div>
        )}
        {ends?.map(({ side, at: [x, y] }) => (
          <span
            key={side}
            className="dk-handle dk-end"
            data-end={side}
            style={{ left: `${(x / PAGE_W) * 100}%`, top: `${(y / PAGE_H) * 100}%` }}
            onPointerDown={(e) => beginPull(e, only!, side)}
          />
        ))}
        {onto && <div className="dk-part" data-onto={pull!.to as string} style={pct(onto)} />}
        {picked && !typing && !drag?.delta && (
          <div className="dk-part" data-part={picked.id} style={pct(grown(picked.rect, REACH))} />
        )}
        {drag?.drop && (
          <span
            className="dk-drop"
            data-axis={drag.drop.line.w === 0 ? 'x' : 'y'}
            style={pct(drag.drop.line)}
          />
        )}
        {drag?.guides.map((g) => (
          <span
            key={`${g.kind} ${g.axis} ${g.at}`}
            className="dk-guide"
            data-kind={g.kind}
            data-axis={g.axis}
            style={pct(guideBox(g))}
          />
        ))}
        {typingId && typingBox && typingLook?.frame && (
          <TypeInPlace
            key={typingCell ? typing!.step : typingId}
            box={pct(typingBox)}
            frame={{
              ...typingLook.frame,
              x: typingLook.frame.x - typingBox.x,
              y: typingLook.frame.y - typingBox.y,
            }}
            look={typingLook}
            accent={accent}
            accents={accentShows(model.theme(), findElement(slide.elements, typingId))}
            text={typing!.text}
            hint={typing!.hint}
            all={!!typing!.all}
            oneLine={findElement(slide.elements, typingId)?.zone === 'title'}
            say={(cited) => model.say([cited], sources.knownFacts())[0]!}
            turns={['text', 'placeholder'].includes(
              findElement(slide.elements, typingId)?.type ?? '',
            )}
            onInput={(length) => onType?.(length > LONG)}
            onKeep={(text) => keepText(typingId, text)}
            inCell={!!typingCell}
            onCells={(text, html) => {
              const table = typingCell && findElement(slide.elements, typingId);
              const cells = table && pastedCells(table, text, html);
              // While the canvas is away it stays words, which are held with the rest of the cell.
              if (!cells || !editable || (cells.length === 1 && cells[0]!.length === 1))
                return null;
              return () => writeTable(setCells(elementNow(typingId) ?? table, typingCell, cells));
            }}
            onTab={(back, save) => {
              if (typingCell) {
                save();
                onQuote?.(null);
                if (nextCell(typingId, typingCell, back)) return;
              }
              // On to the next words of the slide, or the ones before. Past either end the typing is
              // over, and the next Tab leaves from there.
              const all = wordStops();
              const at = all.indexOf(typingId);
              const next = at < 0 ? undefined : all[at + (back ? -1 : 1)];
              save();
              if (!next || !editable) editor.current?.focus({ preventScroll: true });
              // What a group holds is mostly labels, which are typed over.
              else if (!type(next, !boxes.has(next))) openInside(next, undefined, true);
            }}
            onDone={(text, { quote, keys, enter }) => {
              // Words picked when the person leaves the text, such as for Comment, are a quote.
              if (quote && !keys && typingId === selected[0])
                onQuote?.({ element: typingId, text: quote });
              const waits = enter ? wordStops() : [];
              commitText(typingId, text);
              // Enter ends a title: on to the next box that waits for words, or else away from it,
              // so that what is typed next is not stuck to its end.
              const next = waits
                .slice(waits.indexOf(typingId) + 1)
                .find((id) => findElement(slide.elements, id)?.type === 'placeholder');
              if (next && type(next)) return;
              if (enter) setSelected([]);
              if (keys) editor.current?.focus({ preventScroll: true });
            }}
          />
        )}
        {typing?.label && typingBox && (
          <textarea
            key={`${typing.id} ${typing.label}`}
            className="dk-retype dk-relabel"
            data-label={typing.label}
            style={{ ...pct(typingBox), ...lookOf(typed?.look) }}
            defaultValue={typing.text}
            aria-label="Text"
            autoFocus
            onFocus={(e) => typing.all && e.currentTarget.select()}
            onPointerDown={(e) => e.stopPropagation()}
            onBlur={(e) => commitLabel(e.currentTarget.value)}
            onKeyDown={(e) => {
              // The keys of an input method, such as Enter to take a word, are its own.
              if (e.nativeEvent.isComposing) return;
              if (e.key === 'Escape') {
                settled.current = true;
                setTyping(null);
                editor.current?.focus({ preventScroll: true });
              } else if (e.key === 'Tab') {
                // On to the next label of the drawing, or the one before.
                const labels = diagram?.labels ?? [];
                const at = labels.findIndex((l) => l.id === typing.label);
                const next = labels[at + (e.shiftKey ? -1 : 1)];
                if (!next) return;
                e.preventDefault();
                commitLabel(e.currentTarget.value);
                typeLabel(typing.id, next);
              } else if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                commitLabel(e.currentTarget.value);
              }
            }}
          />
        )}
      </div>
    </div>
  );
}

import {
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import { flushSync } from 'react-dom';
import {
  AI_COMMANDS,
  BarOwn,
  Button,
  CanvasBar,
  CanvasBody,
  CanvasShell,
  ClaudeStatus,
  CommandMenu,
  ConnectionNotice,
  ConnectionNoticeSlot,
  ContextMenu,
  formatKeys,
  PageMenu,
  projectFiles,
  Rail,
  REVIEW_KEYS,
  reviewCommands,
  ReviewBar,
  ShortcutSheet,
  StatusBarShell,
  StatusGroup,
  TitleField,
  Tooltip,
  TooltipProvider,
  type MenuEntry,
  useCommandKeys,
  useAllFiles,
  useThemeCommands,
  THE_AI,
  THE_AI_FIRST,
} from '@canvas/design';
import { ChevronDown } from '@canvas/design/icons';
import type { Drawn, Turned } from './history';
import { DeckSession } from './session';
import type { Look, Model, Tweak } from './model';
import { usePack } from './pack';
import { Sources } from './sources';
import { SlideView } from './SlideView';
import { Suggested } from './Suggested';
import { Stage, wordsOf, type Doing, type Focus } from './Stage';
import { InsertMenu } from './InsertMenu';
import { SelectionBar } from './SelectionBar';
import { Typing } from './Fields';
import { useAnyUnsaved } from './pause';
import { Player } from './Player';
import { Presenter } from './Presenter';
import { presentCommands } from './present';
import { onScreen, type Place as TalkPlace } from './talk';
import { IconPicker } from './IconPicker';
import {
  chartMarks,
  freeRoom,
  freeSpot,
  givenBoxes,
  insertElements,
  isGap,
  keepPicture,
  newLine,
  NEW_CHART,
  newChart,
  NEW_TABLE,
  pictureFiles,
  pictureSize,
  hasRoom,
  roomyGap,
  SHAPES,
  iconSpot,
  linePieces,
  partsPlaces,
  wordsPlace,
  type Made,
  type Size,
} from './insert';
import type { Point } from './snapping';
import { Comments, threadMenu, type Quote } from './Comments';
import { seenByClaude, waitsOnClaude, type Part } from './threads';
import { useListening } from './useListening';
import { markOf } from './Marks';
import { textCommands } from './textCommands';
import { Presenting } from './Presenting';
import { drawnPart } from './drawn';
import { fittingSize } from './fitting';
import { ended, followed, joinable } from './lines';
import { Properties } from './Properties';
import { Notes } from './Notes';
import { narrow, RightRail, useMedia } from './RightRail';
import { Tweaks } from './Tweaks';
import { undoClaude, useClaudeAloud } from './useClaude';
import { plain } from './markup';
import { together } from './words';
import { DataGrid } from './DataGrid';
import { asKind, asksMore, hasData, movedCell, namesOf, type At } from './datagrid';
import { controlOf, foundCommands } from './found';
import { withFields } from './properties';
import { changeId, Suggestions } from './Suggestions';
import { settle, type Review } from './review';
import { pictured, type Command } from './commands';
import {
  aligned,
  canReorder,
  closeGap,
  distributed,
  groupElements,
  inFlow,
  isAstray,
  moveDrawn,
  placeOf,
  putBack,
  reorderElements,
  ungroupElements,
  type Side,
  type Spot,
  type Step,
} from './arrange';
import {
  PAGE_H,
  PAGE_W,
  around,
  findElement,
  isFlowing,
  keepNeighbours,
  keepWithin,
  leastAround,
  movedEnds,
  movedTo,
  parts,
  person,
  placed,
  removeElements,
  setElements,
  setNotes,
  setTransition,
  stretched,
  withInner,
  writeSlide,
  type Box,
} from './edit';
import {
  bringFiles,
  copyElements,
  copySlide,
  pasteElements,
  repeated,
  type Clip,
} from './clipboard';
import { readClipboard, useClipboard, type Pasted } from './useClipboard';
import { readDeck, type Element } from './deck';
import { ExportCard, exportCommands, useExport } from './Export';
import { Home, newDeck } from './Home';
import { keepOpen, openAt } from './lastOpen';
import { EmptySlide, NoSlides, rememberClosed, Starter, wasClosed } from './Starter';
import { Filmstrip, forSlides, type Place, type SlideActions } from './Filmstrip';
import { Unopened, useThere } from './Unopened';
import { useZoom, ZoomControl } from './Zoom';
import { focusStoryline, Storyline } from './Storyline';
import { typedOnSlide } from './TypeInPlace';
import { useStay } from './useStay';
import { useFacts } from './useSaid';
import { useLook } from './useLook';
import {
  renameDeck,
  setMode,
  setReview,
  addSlide,
  duplicateSlides,
  holding,
  isHint,
  moveSlides,
  pasteSlides,
  readDeckJson,
  removeSlides,
  saidIn,
  withCell,
  setThought,
  setTitle,
  skipSlides,
  stepsFor,
  waitingBoxes,
  withWords,
  type Words,
} from './slides';

const WORDS = {
  connected: 'Saved',
  saving: 'Saving',
  connecting: 'Connecting',
  offline: 'Offline',
};

/** The comments of the slide on the stage. */
/** What each way does that Claude's changes can land. The engine decides by it, in suggest.rs. */
const MODES = {
  auto: `${THE_AI_FIRST} builds new slides directly. Once a slide has content or the deck is in review, it suggests.`,
  suggest: 'Every change waits for you to accept or reject it.',
  direct: `${THE_AI_FIRST} changes the deck at once. You can still undo each change.`,
};

/** Keys that work on the slide itself, which are no commands. */
const ON_SLIDE: [string, string][] = [
  ['Next element', 'Tab'],
  ['Previous element', 'Shift-Tab'],
  ['Move a little', 'ArrowRight'],
  ['Move further', 'Shift-ArrowRight'],
  ['Delete', 'Delete'],
  ['Let go of the selection', 'Escape'],
];

type Brought = Awaited<ReturnType<typeof bringFiles>>;

const COMMENTS = '.dk-comments:not([hidden])';

/** Whether a field is a slide's title in the storyline, where the keys that move slides work too. */
const inTitle = (field: globalThis.Element) => !!field.closest('.dk-storyline li');

/**
 * Whether undo in a field is the deck's: a cell of a grid with nothing typed in it yet, or a tweak,
 * which holds no words.
 */
const undoes = (field: globalThis.Element) =>
  field.matches('.dk-cell:not([data-draft]), .dk-knob :is(input, select)');

/** Take what is being typed as if the person went elsewhere: what they picked in it is then a quote. */
const leaveWords = () =>
  flushSync(() => {
    const field = document.activeElement;
    if (field instanceof HTMLElement && field.closest('.dk-retype, textarea, input')) field.blur();
  });

/** The text each diagram is drawn from, by its hash, inside groups too. */
function drawingsOf(elements: Element[]): string[] {
  return elements.flatMap((e) => [
    ...(typeof e.rev === 'string' ? [`${String(e.module)} ${e.rev}`] : []),
    ...drawingsOf(Array.isArray(e.children) ? (e.children as Element[]) : []),
  ]);
}

function deckKey(): string | null {
  return new URLSearchParams(location.search).get('deck');
}

export function App() {
  const key = deckKey();
  if (!key) return <NoDeck />;
  return <Linked deckKey={key} />;
}

/** The address without a deck: the page of all files, or the decks alone where there is none. */
function NoDeck() {
  const [own, setOwn] = useState(false);
  useEffect(() => {
    const lead = async () => {
      const response = await fetch('/api/home/where', { cache: 'no-store' });
      const { href } = (await response.json()) as { href?: string };
      if (!href) return setOwn(true);
      const to = new URL(href, location.href);
      to.searchParams.set('kind', 'deck');
      location.replace(to);
    };
    lead().catch(() => setOwn(true));
  }, []);
  if (!own) return null;
  return (
    <TooltipProvider>
      <Home />
    </TooltipProvider>
  );
}

/** The deck a link leads to, or why it does not open. */
function Linked({ deckKey }: { deckKey: string }) {
  const path = deckKey.replace(/^deck:/, '');
  const there = useThere(path);
  if (!there) return null;
  if (!there.there || there.problem) return <Unopened path={path} {...there} />;
  return <DeckPage deckKey={deckKey} />;
}

function DeckPage({ deckKey }: { deckKey: string }) {
  // Made and torn down in one effect, so a remount (StrictMode included) never reuses a closed one.
  const [open, setOpen] = useState<{ session: DeckSession; sources: Sources } | null>(null);
  useEffect(() => {
    const session = new DeckSession(deckKey);
    const sources = new Sources(session.path);
    setOpen({ session, sources });
    return () => {
      session.destroy();
      sources.destroy();
    };
  }, [deckKey]);
  if (!open) return null;
  const talk = new URLSearchParams(location.search).get('presenter');
  if (talk)
    return (
      <TooltipProvider>
        <Presenter id={talk} session={open.session} sources={open.sources} />
      </TooltipProvider>
    );
  return <DeckView session={open.session} sources={open.sources} />;
}

function DeckView({ session, sources }: { session: DeckSession; sources: Sources }) {
  const inPanel = useMedia(narrow);
  const themes = useThemeCommands();
  const state = useSyncExternalStore(session.subscribe, session.getState);
  const { deck, slides } = state.view;
  const pack = usePack(deck ? (deck.pack?.name ?? 'neutral') : undefined);
  const { model, failed: problem } = pack;
  const allFiles = useAllFiles();
  const title = deck?.title;
  useEffect(() => {
    if (title) document.title = title;
  }, [title]);
  // The slide that was open before the page was loaded again.
  const [current, setOpened] = useState<string | null>(() => openAt(session.path));
  // The slides picked in the filmstrip. They are more than the open one only while it is among them.
  const [among, setAmong] = useState<string[]>([]);
  /** Go to a slide, which is then the only one picked. */
  const setCurrent = useCallback((id: string | null) => {
    setAmong([]);
    setOpened(id);
  }, []);
  // The rail beside the slide, on a window too narrow for it.
  const [details, setDetails] = useState(false);
  /** Reach for a control in the rail, once the rail shows. */
  const inRail = (control: string, act: (found: HTMLElement) => void) => {
    if (narrow.matches) flushSync(() => setDetails(true));
    setTimeout(() => {
      const found = document.querySelector<HTMLElement>(control);
      if (found) act(found);
    });
  };
  /** Begin a comment or a question, or go on with the one already begun. */
  const compose = (kind: 'comment' | 'ask') => {
    leaveWords();
    const begin = (comments: HTMLElement) => {
      const begun = comments.querySelector<HTMLElement>('[data-draft] textarea');
      if (begun) begun.focus();
      // At once, so that the first words typed after the key are not lost.
      else flushSync(() => comments.querySelector<HTMLElement>(`[data-begin="${kind}"]`)?.click());
    };
    // Where it is there already, at once: words typed right after the key would go to the slide.
    const there = !narrow.matches && document.querySelector<HTMLElement>(COMMENTS);
    if (there) begin(there);
    else inRail(COMMENTS, begin);
  };
  const editable = state.connection === 'connected' && state.synced;
  const held = useStay(state.connection === 'offline');
  // The comments quote the words of elements, which may cite facts.
  const cited = useMemo(
    () => state.threads.length > 0 && JSON.stringify(slides).includes('{{fact:'),
    [state.threads, slides],
  );
  useFacts(sources, cited);
  const saidPlainly = (text: string) => model?.say([text], sources.knownFacts())[0] ?? text;
  const exporting = useExport(session.path, session.doc, !editable, { slides, said: saidPlainly });
  const fieldHolds = useAnyUnsaved();
  const pill = editable && (fieldHolds || state.saving !== 'saved') ? 'saving' : state.connection;
  const { suggestions } = state;
  const reviews = useMemo(() => {
    const none = new Map<string, Review>();
    if (!model || !deck || suggestions.length === 0) return none;
    try {
      return new Map(model.review(deck, slides, suggestions).map((r) => [r.id, r]));
    } catch {
      return none;
    }
  }, [model, deck, slides, suggestions]);
  const tweaks = useMemo(() => {
    if (!model || !deck?.tweaks) return [];
    try {
      return model.tweaks(deck, slides);
    } catch {
      return [];
    }
  }, [model, deck, slides]);
  // A diagram drawn over names its new text here before the page looks at its files again.
  const drawings = useMemo(() => drawingsOf(slides.flatMap((s) => s.elements)).join(), [slides]);
  useEffect(() => void sources.recheck(), [sources, drawings]);
  // Notes and copies cite facts too, not only the slides drawn.
  useEffect(() => void sources.facts(), [sources]);
  const open = suggestions.filter((s) => (reviews.get(s.id)?.changes.length ?? 0) > 0);
  // The filmstrip: the deck's slides, with the ones Claude suggests adding where they would go.
  const strip: Place[] = slides.map((slide, i) => ({
    slide,
    n: i + 1,
  }));
  for (const s of open) {
    const after = reviews.get(s.id)?.after;
    if (s.kind !== 'slide' || s.before || !after) continue;
    if (strip.some((e) => e.slide.id === after.id)) continue;
    const next = strip.findIndex((e) => e.n !== null && e.n > (s.at ?? slides.length));
    strip.splice(next < 0 ? strip.length : next, 0, { slide: after, n: null });
  }
  const ghost = strip.find((e) => e.n === null && e.slide.id === current)?.slide;
  // When the open slide leaves the deck, the one before it opens, or else the one after.
  const places = useRef<string[]>([]);
  const nearest = () => {
    const at = places.current.indexOf(current ?? '');
    const near = [...places.current.slice(0, at + 1).reverse(), ...places.current.slice(at + 1)];
    return slides.find((s) => s.id === near.find((id) => slides.some((x) => x.id === id)));
  };
  const shown = ghost
    ? undefined
    : (slides.find((s) => s.id === current) ?? (current ? nearest() : undefined) ?? slides[0]);
  const n = shown ? slides.indexOf(shown) + 1 : 0;
  const here = ghost ?? shown;
  const onSlide = open.filter((s) => s.kind === 'slide' && s.slide === here?.id);
  // A new order, and changes to a slide that has left the deck, which can only be rejected.
  const onDeck = open.filter(
    (s) => s.kind === 'order' || !strip.some((e) => e.slide.id === s.slide),
  );
  const [note, setNote] = useState<string | null>(null);
  const settleThem = (ids: string[], accept: boolean, key?: string) => {
    if (!model || !deck || !editable) return;
    try {
      const out = settle(session.doc, model, deck, slides, suggestions, ids, accept, key);
      const why = out.skipped.map((s) => s.why);
      setNote(why.length > 0 ? `Not everything could go in: ${why.join('; ')}.` : null);
    } catch (e) {
      setNote(`Nothing changed: ${e instanceof Error ? e.message : String(e)}`);
    }
  };
  /** Settle the whole deck, and go back to the slide with the keys. */
  const settleAll = (accept: boolean) => {
    const ids = open.map((s) => s.id);
    settleThem(ids, accept);
    backToSlide();
  };
  // The slide with every suggestion on it that can still go in.
  const suggested = useMemo(() => {
    const list = suggestions.filter((s) => s.kind === 'slide' && s.slide === shown?.id);
    if (!model || !deck || !shown || list.length === 0) return undefined;
    try {
      const out = model.settle(deck, slides, list, true);
      if (out.removed.includes(shown.id)) return null;
      return out.slides.find((s) => s.id === shown.id);
    } catch {
      return undefined;
    }
  }, [model, deck, slides, suggestions, shown]);
  // Opened with suggestions on it, a slide shows both ways at once. When they come while the person
  // is on it, it stays as large as it was until they ask to compare.
  const proposed = suggestions.some((s) => s.kind === 'slide' && s.slide === shown?.id);
  const [compare, setCompare] = useState<{ slide?: string; on: boolean }>({ on: false });
  if (shown && compare.slide !== shown.id) setCompare({ slide: shown.id, on: proposed });
  else if (compare.on && !proposed) setCompare({ slide: shown?.id, on: false });
  const toggleCompare = () => setCompare({ slide: shown?.id, on: !compare.on });
  /** Every open change, as the slides go, and those about the deck after them. */
  const changes = [
    ...strip.flatMap((e) => open.filter((s) => s.kind === 'slide' && s.slide === e.slide.id)),
    ...onDeck,
  ].flatMap((s) =>
    reviews.get(s.id)!.changes.map((c) => ({
      id: changeId(s.id, c.key),
      key: c.key,
      suggestion: s.id,
      stale: !!c.stale,
      // One about the deck shows beside whatever slide is open.
      slide: onDeck.includes(s) ? undefined : s.slide,
      reason: c.reason,
    })),
  );
  /** The change the arrows went to last, for as long as its slide is open. */
  const [reached, setReached] = useState<string | null>(null);
  const meant = changes.find((c) => c.id === reached && (!c.slide || c.slide === here?.id));
  const step = (by: 1 | -1) => {
    if (changes.length === 0) return;
    let at = meant ? changes.indexOf(meant) + by : -1;
    if (!meant) {
      // From a slide with changes the first of them is next, or else that of the slide after it.
      const places = changes.map((c) =>
        c.slide ? strip.findIndex((e) => e.slide.id === c.slide) : strip.length,
      );
      const now = strip.findIndex((e) => e.slide.id === here?.id);
      at = by > 0 ? places.findIndex((p) => p >= now) : places.findLastIndex((p) => p <= now);
      if (at < 0) at = by > 0 ? 0 : -1;
    }
    at = (at + changes.length) % changes.length;
    const to = changes[at]!;
    setReached(to.id);
    if (to.slide) {
      setCompare({ slide: to.slide, on: true });
      setCurrent(to.slide);
    }
    setSpoken(`Suggestion ${at + 1} of ${changes.length}. ${to.reason}`);
  };
  /** Settle the one that the bar went to, and go on to the one after it. */
  const settleOne = (accept: boolean) => {
    if (!meant) return;
    const next = changes[changes.indexOf(meant) + 1] ?? changes.find((c) => c !== meant);
    settleThem([meant.suggestion], accept, meant.key);
    // Words being typed are on the slide by now. The typing ends, or it could go over what came in.
    if (!next || typedOnSlide(document.activeElement)) backToSlide();
    if (!next) return;
    setReached(next.id);
    if (next.slide) setCurrent(next.slide);
  };
  /** Beside the slide they always show, so there it goes to the first that waits. */
  const toReview = () => {
    if (inPanel) return setDetails(!details);
    if (count > 0) return step(1);
    const first = state.threads.find((t) => t.status !== 'resolved');
    if (!first) return inRail(COMMENTS, (at) => at.querySelector('button')?.focus());
    setCurrent(first.anchor.slide);
    inRail(`[data-thread="${first.id}"]`, () => setAsked({ thread: first.id }));
  };
  const canAccept = open.some((s) => reviews.get(s.id)!.changes.some((c) => !c.stale));
  const count = open.reduce((sum, s) => sum + reviews.get(s.id)!.changes.length, 0);
  const shownId = shown?.id;
  const flagged = new Set(open.flatMap((s) => (s.slide ? [s.slide] : [])));
  const skipped = deck?.skipped ?? [];

  // Spoken to screen readers: what the person did to the deck, where the change is easy to miss.
  const [spoken, say] = useState({ words: '', n: 0 });
  /** Say something to a screen reader, also when it is what was said last. */
  const setSpoken = useCallback((words: string) => say(({ n }) => ({ words, n: n + 1 })), []);
  const canEdit = editable && !!deck;
  /** An action that writes, which does nothing while the page is out of step with the engine. */
  const guarded =
    <A extends unknown[]>(act: (...args: A) => void) =>
    (...args: A) => {
      if (canEdit) act(...args);
      else setNote('Nothing changed: the deck is still connecting.');
    };
  /** Open a slide that was just made, with the keys on it, so that typing goes into its title. */
  const onNew = (id: string) => {
    setCurrent(id);
    setFocus({ ids: [], then: 'keys' });
  };
  const chosen = useMemo(() => {
    if (!shownId) return [];
    const kept = slides.map((s) => s.id).filter((id) => among.includes(id));
    return kept.includes(shownId) ? kept : [shownId];
  }, [among, slides, shownId]);
  const pickSlides = (ids: string[], open: string) => {
    setAmong(ids);
    setOpened(open);
    if (ids.length > 1) setSpoken(`${ids.length} slides selected.`);
  };
  /** Say what was done to slides. */
  const saidOf = (ids: string[], what: string) =>
    setSpoken(ids.length > 1 ? `${ids.length} slides ${what}.` : `Slide ${what}.`);
  const slideActions: SlideActions = {
    add: guarded((after) => {
      onNew(addSlide(session.doc, after));
      setSpoken('New slide added.');
    }),
    duplicate: guarded((ids) => {
      const made = duplicateSlides(
        session.doc,
        slides.filter((s) => ids.includes(s.id)),
      );
      if (made.length === 0) return;
      pickSlides(made, made[0]!);
      saidOf(made, 'duplicated');
    }),
    move: guarded((ids, after) => {
      moveSlides(session.doc, ids, after);
      pickSlides(ids, ids.includes(shownId ?? '') ? shownId! : ids[0]!);
      const at = readDeckJson(session.doc).slides.findIndex((s) => ids.includes(s));
      saidOf(ids, `moved to position ${at + 1}`);
    }),
    skip: guarded((ids, skip) => {
      skipSlides(session.doc, ids, skip);
      saidOf(ids, skip ? 'skipped' : 'no longer skipped');
    }),
    remove: guarded((ids) => {
      const last = slides.findLastIndex((s) => ids.includes(s.id));
      const left = (list: typeof slides) => list.filter((s) => !ids.includes(s.id));
      const next = left(slides.slice(last))[0] ?? left(slides).at(-1);
      if (ids.includes(shownId ?? '')) setCurrent(next?.id ?? null);
      removeSlides(session.doc, ids);
      saidOf(ids, 'deleted');
    }),
  };
  const turn = (way: 'undo' | 'redo') => {
    const tell = (done: Turned) => {
      const left = {
        all: null,
        some: 'Part of that changed since, so that part was left as it is.',
        refused: 'That changed since, so it was left as it is.',
        failed: 'Nothing changed: the canvas has stopped.',
      }[done];
      setNote(left);
      // The note speaks for itself.
      setSpoken(left ? '' : way === 'undo' ? 'Undone.' : 'Done again.');
    };
    const before = readDeckJson(session.doc).slides;
    const over = (done: Turned) => {
      // A slide that is back in the deck is what the person wants to see.
      const back = readDeckJson(session.doc).slides.filter((id) => !before.includes(id));
      if (back.length > 0) pickSlides(back, back[0]!);
      tell(done);
    };
    const done = session.history[way]();
    if (typeof done === 'string') over(done);
    else void done.then(over);
  };
  useClaudeAloud(state.claude, deck?.slides ?? [], setSpoken);
  const { undoable } = state;
  // The change being taken back, until the engine names the one before it. Presses until then wait,
  // and each takes back one more that was there when it was pressed.
  const taking = useRef({ n: null as number | null, busy: false, more: 0 });
  const takeNext = () => {
    const now = taking.current;
    if (now.busy || undoable.n === now.n) return;
    // Something newer of Claude's is not what the person asked to take back.
    const older = undoable.n !== null && now.n !== null && undoable.n < now.n;
    now.more = older ? now.more : 0;
    now.n = null;
    if (now.more === 0) return;
    now.more -= 1;
    void takeBack();
  };
  const next = useRef(takeNext);
  next.current = takeNext;
  useEffect(() => next.current(), [undoable.n]);
  const takeBack = async () => {
    const { n } = undoable;
    const now = taking.current;
    if (n === null) return;
    if (now.busy || now.n === n) {
      now.more += 1;
      return;
    }
    now.n = n;
    now.busy = true;
    const { doc } = session;
    const { done, slides: touched, over, n: taken } = await undoClaude(session, n);
    now.busy = false;
    now.n = taken;
    // What came of this one is for the person to read before any more goes.
    if (done !== 'all' || !over) now.more = 0;
    if (!over) now.n = null;
    next.current();
    const left = {
      all: null,
      some: `Part of ${THE_AI}’s change was changed since, so that part was left as it is.`,
      refused: `${THE_AI_FIRST}’s change was changed since, so it was left as it is.`,
      failed: 'Nothing changed: the canvas has stopped.',
    }[done];
    setNote(left);
    if (done === 'refused' || done === 'failed') return;
    setSpoken(left ? '' : `${THE_AI_FIRST}’s last change is undone.`);
    // Show it, unless it is on the slide already open.
    const on = touched.filter((id) => readDeckJson(doc).slides.includes(id));
    if (on[0] && !on.includes(shownId ?? '')) setCurrent(on[0]);
  };
  /** Write a label into the diagram's drawing module, by its id there, one after another. */
  const labelling = useRef<Promise<unknown>>(Promise.resolve());
  const relabel = (
    at: { slide: string; element: string; label: string },
    text: string,
    was: string,
  ) => {
    const write = (text: string, was: string) => {
      const sent = labelling.current.then(async (): Promise<[Turned, string]> => {
        try {
          const response = await fetch('/api/deck/label', {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify({ deck: session.path, ...at, text, was }),
          });
          if (!response.ok) return ['refused', await response.text()];
          const { before, after } = (await response.json()) as { before: Drawn; after: Drawn };
          session.history.redrawn(at.slide, at.element, before, after);
          // The document says so a moment later, and the next undo reads it there.
          await session.until((doc) =>
            [...doc.getMap('elements').entries()].some(
              ([key, text]) =>
                key.startsWith(`${at.slide}/`) && String(text).includes(`"rev":"${after.rev}"`),
            ),
          );
        } catch {
          return ['failed', 'the canvas has stopped'];
        }
        await sources.recheck();
        return ['all', ''];
      });
      labelling.current = sent;
      return sent;
    };
    const forget = session.history.did({
      undo: () => write(was, text).then(([done]) => done),
      redo: () => write(text, was).then(([done]) => done),
    });
    void write(text, was).then(([done, why]) => {
      if (done !== 'all') forget();
      setNote(done === 'all' ? null : `The label was not changed: ${why}.`);
    });
  };
  const writeTweaks = (how: (list: Tweak[]) => unknown) => {
    const now = readDeckJson(session.doc);
    const { tweaks, ...rest } = now;
    const list = how((tweaks as Tweak[] | undefined) ?? []);
    const next = Array.isArray(list) && list.length > 0 ? { ...rest, tweaks: list } : rest;
    session.doc.getMap('deck').set('json', JSON.stringify(next));
  };
  const moveTweak = (id: string, value: Tweak['value'], held?: string) => {
    // From the document as it is now: a drag moves on faster than the page is drawn.
    const now = readDeck(session.doc);
    try {
      const out = model!.tweak(now.deck!, now.slides, id, value);
      if (out.slides.length === 0)
        return setNote('Nothing changed: the slides hold nothing this can set.');
      const write = () => {
        for (const slide of out.slides) writeSlide(session.doc, slide);
        writeTweaks(() => out.tweaks);
      };
      person(session.doc, write, held ? `held ${held}` : `tweak ${id}`);
      setNote(null);
    } catch (e) {
      setNote(`Nothing changed: ${e instanceof Error ? e.message : String(e)}.`);
    }
  };
  const go = (by: 1 | -1) => {
    const at = strip.findIndex((e) => e.slide.id === here?.id);
    const next = strip[at + by];
    if (next) setCurrent(next.slide.id);
  };
  // Words typed in the storyline as the connection dropped, by slide (null for the governing
  // thought). They show there, and go into the deck once it is back.
  const [unsaved, setUnsaved] = useState(new Map<string | null, string>());
  const saveLine = (id: string | null, text: string, step?: string) => {
    if (!canEdit) return setUnsaved((all) => new Map(all).set(id, text));
    if (id === null) setThought(session.doc, text, step);
    else setTitle(session.doc, id, text, step);
  };
  useEffect(() => {
    if (!canEdit || unsaved.size === 0) return;
    for (const [id, text] of unsaved) saveLine(id, text);
    setUnsaved(new Map());
  });
  // The same for speaker notes, with what each slide's were when the person began.
  const [heldNotes, setHeldNotes] = useState(new Map<string, { text: string; from: string }>());
  const notesOf = (id: string) =>
    (state.notes.get(id) ?? '').replace(/\r\n?/g, '\n').replace(/\n$/, '');
  const saveNotes = (id: string, text: string, from: string, step?: string) => {
    if (canEdit) {
      // The slide may have gone with the person still in its notes.
      if (!readDeckJson(session.doc).slides.includes(id)) return '';
      const next = together(from, text, notesOf(id));
      setNotes(session.doc, id, next, step);
      return next;
    }
    setHeldNotes((all) => new Map(all).set(id, { text, from: all.get(id)?.from ?? from }));
    return text;
  };
  useEffect(() => {
    if (!canEdit || heldNotes.size === 0) return;
    for (const [id, held] of heldNotes) saveNotes(id, held.text, held.from);
    setHeldNotes(new Map());
  });
  // And for words typed on a slide.
  const [heldWords, setHeldWords] = useState<Words[]>([]);
  const onSlideNow = useMemo(() => shown && holding(shown, heldWords), [shown, heldWords]);
  useEffect(() => {
    if (!canEdit || heldWords.length === 0) return;
    const elementsOf = (id: string) =>
      readDeck(session.doc).slides.find((s) => s.id === id)?.elements ?? [];
    // Where each cell is now, before any of them is written and the table looks different again.
    const found = heldWords.flatMap((held) => {
      const { cell, names } = held;
      if (!cell || !names) return held;
      const table = findElement(elementsOf(held.slide), held.element);
      const now = table?.type === 'table' && movedCell(cell, names, namesOf(table, names));
      return now ? { ...held, cell: now } : [];
    });
    for (const held of found) {
      const slide = readDeck(session.doc).slides.find((s) => s.id === held.slide);
      const at = findElement(slide?.elements ?? [], held.element);
      if (!slide || !at) continue;
      // Someone else may have changed them meanwhile.
      const text = together(held.from, held.text, saidIn(at, held.cell));
      const now = held.cell
        ? withCell(slide, held.element, held.cell, text)
        : withWords(slide, held.element, text);
      if (now) setElements(session.doc, slide.id, [now]);
    }
    setHeldWords([]);
  });
  const listed = deck?.slides ?? [];
  const moves = stepsFor(listed, chosen);
  const allSkipped = chosen.length > 0 && chosen.every((id) => skipped.includes(id));
  const [selected, setSelected] = useState<string[]>([]);
  const [focus, setFocus] = useState<Focus | undefined>(undefined);
  const drawnAt = useRef(new Map<string, Spot>());
  // The same, for what is drawn from it.
  const [spots, setSpots] = useState(drawnAt.current);
  const drawnLines = useRef(new Map<string, [number, number][]>());
  const [looks, setLooks] = useState<Record<string, Look>>({});
  const setPlaces = useCallback(
    (places: Map<string, Spot>, lines: typeof drawnLines.current, looks: Record<string, Look>) => {
      drawnAt.current = places;
      setSpots(places);
      setLooks(looks);
      drawnLines.current = lines;
    },
    [],
  );
  /** What the person is in the middle of on the slide. */
  const [doing, setDoing] = useState<Doing>(null);
  const [menu, setMenu] = useState(false);
  const [sheet, setSheet] = useState(false);
  const [started, setStarted] = useState(() => wasClosed(session.path));
  const stage = useRef<HTMLElement>(null);
  const zoom = useZoom(stage);
  // The chrome fades while the person types on the slide, until the pointer moves or they
  // are done.
  const [quiet, setQuiet] = useState(false);
  useEffect(() => {
    if (!quiet) return;
    const wake = () => setQuiet(false);
    addEventListener('pointermove', wake, { once: true });
    return () => removeEventListener('pointermove', wake);
  }, [quiet]);
  const [quote, setQuote] = useState<Quote | null>(null);
  const [part, setPart] = useState<Part | null>(null);
  /** The comment whose mark on the slide was pressed. */
  const [asked, setAsked] = useState<{ thread: string } | null>(null);
  const [storyline, setStoryline] = useState(false);
  const comparable = !storyline && !!suggested;
  const comparing = comparable && compare.on;
  useEffect(() => {
    if (!comparing) return;
    // The last step back: what is open, typed or selected takes the key first.
    const back = (e: KeyboardEvent) => {
      const at = e.target as HTMLElement;
      const field = at.matches?.(
        'input, textarea, select, [contenteditable]:not([data-canvas-keys])',
      );
      if (e.key !== 'Escape' || e.defaultPrevented || e.isComposing || field) return;
      setCompare({ slide: shown?.id, on: false });
    };
    addEventListener('keydown', back);
    return () => removeEventListener('keydown', back);
  }, [comparing, shown?.id]);
  const toggleStoryline = () => {
    // A field saves when it loses focus, which it does not when it is taken off the page.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    // Nothing on a slide is selected in the storyline, so a comment there is on the whole slide.
    setSelected([]);
    setFocus(undefined);
    setQuote(null);
    setPart(null);
    setAmong([]);
    setStoryline(!storyline);
    // Back on the slide, the keys go on from there; the storyline takes them itself.
    if (storyline) setFocus({ ids: [], then: 'keys' });
  };
  const all = open.map((s) => s.id);

  // The selection can hold elements that just went away; those drop out.
  const picked = shown ? parts(shown.elements).filter((e) => selected.includes(e.id)) : [];
  // The review bar floats over the foot of the slide until the person lets go of what they are at,
  // so that the slide does not move under their hands.
  const [room, setRoom] = useState(false);
  if (count === 0 ? room : !room && (comparing || (picked.length === 0 && !doing)))
    setRoom(count > 0);
  const pickedIds = picked.map((e) => e.id);
  const arrange = (how: (boxes: Map<string, Box>) => Map<string, Box>) =>
    moveDrawn(session.doc, shown!, pickedIds, drawnAt.current, how);
  const layoutZones = useMemo(
    () => (model && shown ? model.zones(shown.layout) : []),
    [model, shown?.layout],
  );
  const zones = useMemo(() => layoutZones.map((z) => z.name), [layoutZones]);
  const theme = useMemo(() => model?.theme(), [model]);
  const only = picked.length === 1 ? picked[0]! : undefined;
  const placeNow = (e: Element) => placeOf(e) ?? spots.get(e.id)?.place;
  const onlyPlace = only && placeNow(only);
  // A picture shown whole is as large as it is drawn, whatever box it was put in.
  const shaped = only?.type === 'image' && only.fit !== 'cover';
  const overBy = (only && looks[only.id]?.over) || 0;
  const over = useMemo(() => {
    if (!model || !shown || !only || !onlyPlace || overBy === 0) return undefined;
    const { size } = looks[only.id]!;
    return { lines: overBy, size: fittingSize(model, sources, shown, only, onlyPlace, size) };
  }, [model, sources, shown, only, onlyPlace, overBy, looks]);
  /** The things picked that have a size, when there are several, and the box around them. */
  const sized = picked.length > 1 ? picked.filter((e) => e.type !== 'connector') : [];
  const drawnSizes = sized.flatMap((e) => spots.get(e.id)?.drawn ?? []);
  const severalPlace = (sized.length > 1 && around(drawnSizes)) || undefined;
  const moveSeveral = guarded((box: Box, tag?: string) => {
    const whole = severalPlace!;
    const least = leastAround(whole, drawnSizes, 0.25);
    const to = keepWithin({
      ...box,
      w: Math.min(PAGE_W, Math.max(least.w, box.w)),
      h: Math.min(PAGE_H, Math.max(least.h, box.h)),
    });
    const places = new Map([...spots].map(([id, spot]) => [id, spot.place]));
    const all = picked.flatMap((e) => {
      if (e.type === 'connector') return movedEnds(e, (at) => stretched(at, whole, to)) ?? [];
      // A picture shown whole is as large as it is drawn, whatever box it was put in.
      const shaped = e.type === 'image' && e.fit !== 'cover';
      const place = (shaped && spots.get(e.id)?.drawn) || placeNow(e);
      return place ? placed(e, stretched(place, whole, to)) : [];
    });
    const kept = keepNeighbours(shown!, pickedIds, places);
    setElements(session.doc, shown!.id, [...all, ...kept], tag && `${tag} ${pickedIds.join(' ')}`);
  });
  const move = guarded((box: Box, tag?: string) => {
    const places = new Map([...spots].map(([id, spot]) => [id, spot.place]));
    const kept = keepNeighbours(shown!, pickedIds, places);
    const onPage = { ...box, w: Math.min(PAGE_W, box.w), h: Math.min(PAGE_H, box.h) };
    // What stands on a box goes along with it, but not as only its size changes.
    const from =
      onlyPlace && box.w === onlyPlace.w && box.h === onlyPlace.h ? onlyPlace : undefined;
    const all = [placed(only!, keepWithin(onPage), from), ...kept];
    setElements(session.doc, shown!.id, all, tag && `${tag} ${shown!.id} ${only!.id}`);
  });
  const solid = picked.filter((e) => e.type !== 'connector').length;
  const canShow = !!model && !!shown && !storyline;
  /** As `new_deck` leaves it, so the person is at the very beginning. */
  const onlyCover = strip.length === 1 && shown?.layout === 'cover';
  const canArrange = canEdit && canShow;
  // With a second slide the person knows how to go on, also once it is gone again.
  useEffect(() => {
    if (strip.length < 2) return;
    rememberClosed(session.path);
    setStarted(true);
  }, [strip.length > 1]);
  // A deck just made has the keys on its slide, so that typing works at once.
  const fresh = canArrange && onlyCover && waitingBoxes(shown, zones).length > 0;
  const greeted = useRef(false);
  useEffect(() => {
    if (!canArrange || greeted.current) return;
    greeted.current = true;
    if (fresh && document.activeElement === document.body) setFocus({ ids: [], then: 'keys' });
  }, [canArrange, fresh]);
  const edge = (to: Step) => !!shown && canReorder(shown, pickedIds, to);
  const [icons, setIcons] = useState(false);
  // The cells of the selected chart or table, open until something else is selected.
  const [cells, setCells] = useState<{ id: string; start: At } | null>(null);
  // The chart or table with its cells open, which can be inside the selected group.
  const celled = only && cells ? findElement([only], cells.id) : undefined;
  const data = canShow && hasData(celled) ? celled : undefined;
  const openCells = (id: string, start: At = { row: 0, column: 0 }) => {
    setDetails(false);
    setCells({ id, start });
  };
  useEffect(() => {
    if (!celled) setCells(null);
    // Not on every new list of the same selection: a chart just put in opens before it is selected.
  }, [only?.id]);
  const [noting, setNoting] = useState(false);
  const toggleNotes = () => {
    if (noting && !data) return setNoting(false);
    // The notes and the cells of a chart take the same place, and the details would be over them.
    setCells(null);
    setDetails(false);
    setNoting(true);
    // Once the field is there, typing goes on in it.
    setTimeout(() => document.querySelector<HTMLElement>('.dk-notes-field')?.focus());
  };
  const files = useRef<HTMLInputElement>(null);
  const drawnBoxes = () => [...drawnAt.current.values()].map((spot) => spot.drawn);
  /**
   * What takes room on the open slide, with anything just added that is not drawn yet. Empty boxes of
   * the layout do too, unless only what is `written` counts, or of a chart only its `marks`.
   */
  const takenBoxes = (of?: 'written' | 'marks') => {
    const types = new Map(parts(shown?.elements ?? []).map((e) => [e.id, e.type]));
    const empty = of ? (shown?.elements.filter(isHint).map((e) => e.id) ?? []) : [];
    const drawn = [...drawnAt.current].flatMap(([id, spot]) => {
      const type = types.get(id);
      if (empty.includes(id)) return [];
      if (type === 'text') return wordsPlace(id) ?? spot.drawn;
      if (of === 'marks' && type === 'chart') return chartMarks(id);
      return (type === 'diagram' && partsPlaces(id, spot.drawn)) || spot.drawn;
    });
    // The box a chart or a diagram was given says less than what is drawn in it.
    const known = [...drawnAt.current.keys()].filter((id) =>
      ['chart', 'diagram'].includes(types.get(id) ?? ''),
    );
    return [
      ...drawn,
      ...linePieces(drawnLines.current.values()),
      ...givenBoxes(session.doc, shownId!, known),
    ];
  };
  /** The selected placeholder, which something new takes the place of, unless it is the title. */
  const gap = picked.length === 1 && isGap(picked[0]) ? picked[0]!.id : undefined;
  /** The box of the layout a chart, a table or a picture goes in, with nothing picked. */
  const openGap = () => {
    if (picked.length > 0) return gap;
    const places = new Map([...drawnAt.current].map(([id, spot]) => [id, spot.place]));
    return roomyGap(shown?.elements ?? [], places);
  };
  const insert = guarded((element: Made, size?: Size, then: Focus['then'] = 'keys') => {
    const large = ['table', 'chart', 'image'].includes(element.type);
    const fills = large ? openGap() : ['icon', 'text'].includes(element.type) ? gap : undefined;
    // A chart or a text takes a smaller place rather than one on top of the words.
    const roomy = ['chart', 'placeholder'].includes(element.type);
    const [taken, written, marks] = [takenBoxes(), takenBoxes('written'), takenBoxes('marks')];
    const spot = () => {
      if (!size) return undefined;
      if (element.type === 'icon') return iconSpot(size, taken, written, marks);
      if (roomy) return freeRoom(size, taken, written, marks);
      return freeSpot(size, taken, undefined, written, marks);
    };
    const box = spot();
    const ids = insertElements(session.doc, shownId!, [{ element, box, fills }]);
    // Its cells are what comes next, unless it was pasted with something in them. A table's are typed
    // in where they are.
    setFocus({ ids, then: element === NEW_TABLE ? 'type' : then });
    if (element.type === 'chart' && ids[0]) openCells(ids[0]);
    setSpoken('Added to the slide.');
  });
  const openSlide = useRef(shownId);
  openSlide.current = shownId;
  const connected = useRef(canEdit);
  connected.current = canEdit;
  /** Keep picture files with the deck and put them on the open slide, from `at` on when dropped. */
  const addPictures = async (list: File[], at?: Point, fills?: string) => {
    const slide = shownId;
    if (!slide) return;
    if (!canEdit) return setNote('Nothing changed: the deck is still connecting.');
    if (list.length === 0)
      return setNote('Only pictures can go on a slide: PNG, JPEG, SVG, GIF or WebP.');
    setNote(list.length === 1 ? 'Adding the picture.' : `Adding ${list.length} pictures.`);
    const [drawn, words] = [takenBoxes(), takenBoxes('written')];
    const kept = await Promise.allSettled(list.map((file) => keepPicture(session.path, file)));
    if (!connected.current) return setNote('The picture was not added: the connection dropped.');
    // With anything added while the files were on their way.
    const given = givenBoxes(session.doc, slide);
    const [taken, written] = [
      [...drawn, ...given],
      [...words, ...given],
    ];
    const made = [];
    const why: string[] = [];
    for (const k of kept) {
      if (k.status === 'rejected') {
        why.push(k.reason instanceof Error ? k.reason.message : String(k.reason));
        continue;
      }
      const size = pictureSize(k.value);
      const box = at ? freeSpot(size, taken, at) : freeRoom(size, taken, written);
      taken.push(box);
      written.push(box);
      const element = { type: 'image', src: k.value.src, alt: '' };
      made.push({ element, box, fills: made.length === 0 ? fills : undefined });
    }
    const ids = made.length > 0 ? insertElements(session.doc, slide, made) : [];
    if (ids.length > 0) setSpoken('Added to the slide.');
    // Where the person has gone on to another slide or to typing, what they do there is left alone.
    const busy = document.activeElement?.matches(
      'input:not([type="file"]), textarea, [contenteditable]:not(.dk-catch)',
    );
    if (ids.length > 0 && openSlide.current === slide && !busy) setFocus({ ids, then: 'keys' });
    setNote(why.length > 0 ? `Not every picture could be added: ${why.join('; ')}.` : null);
  };
  /** Where things on the slide start, which a copy steps aside from. */
  const drawnSpots = (): [number, number][] => [
    ...drawnBoxes().map((b): [number, number] => [b.x, b.y]),
    ...[...drawnLines.current.values()].map((line) => line[0]!),
  ];
  /** Put something copied on the open slide, or after it when it is a slide. */
  const pasteClip = async (copied: Clip) => {
    if (!model) return;
    const on = openSlide.current;
    const drawn = drawnSpots();
    let brought: Brought[];
    try {
      brought = [];
      for (const one of [copied, ...(copied.more ?? [])])
        brought.push(await bringFiles(one, session.path));
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      return setNote(`Nothing was pasted, as its files could not be copied: ${why}.`);
    }
    if (!connected.current) return setNote('Nothing was pasted: the connection dropped.');
    const { clip } = brought[0]!;
    const missing = [...new Set(brought.flatMap((b) => b.missing))];
    const slide = readDeck(session.doc).slides.find((s) => s.id === on);
    if (clip.slide) {
      const after = chosen.at(-1) ?? listed.at(-1) ?? null;
      const copies = brought.map(({ clip }) => ({ slide: clip.slide!, notes: clip.notes }));
      const ids = pasteSlides(session.doc, slide ? after : (listed.at(-1) ?? null), copies);
      pickSlides(ids, ids[0]!);
      saidOf(ids, 'pasted');
    } else if (slide) {
      const zones = model.zones(slide.layout).map((z) => z.name);
      const ids = pasteElements(session.doc, slide, clip.elements!, zones, drawn, clip.css);
      if (openSlide.current === on) setFocus({ ids, then: 'keys' });
      setSpoken('Pasted.');
    }
    setNote(
      missing.length > 0 ? `Pasted without some of what it reads: ${missing.join('; ')}.` : null,
    );
  };
  /** Whether the person is in the filmstrip, where copying is about the slide. */
  const inFilmstrip = () => !!document.activeElement?.closest('.dk-filmstrip');
  /** The deck's facts for a copy to carry, unless they could not be read. */
  const factsRead = () => {
    const known = sources.knownFacts();
    return known && !known.error ? model!.facts(known) : undefined;
  };
  const copyPicked = () =>
    copyElements(
      model!,
      session.path,
      shown!,
      pickedIds,
      new Map([...drawnAt.current].map(([id, spot]) => [id, spot.place])),
      drawnLines.current,
      factsRead(),
    );
  /**
   * The empty box that pasted words go in: the picked one, or with nothing picked the one that typing
   * goes in. Several lines or a list are no title, so they go in the largest of the others.
   */
  const emptyBox = (words: string): Element | undefined => {
    if (picked.length > 0) return only?.type === 'placeholder' ? only : undefined;
    const boxes = waitingBoxes(shown!, zones);
    const others = boxes.filter((e) => e.zone !== 'title');
    if (!/\n|^- /.test(words)) return boxes[0];
    if (others.length === 0) return undefined;
    const area = (e: Element) => {
      const place = placeNow(e);
      return place ? place.w * place.h : 0;
    };
    return others.reduce((most, e) => (area(e) > area(most) ? e : most));
  };
  const paste = ({ clip, pictures, text, rows }: Pasted) => {
    if (storyline || (!shown && !clip?.slide)) return;
    if (!canEdit) return setNote('Nothing was pasted: the deck is still connecting.');
    if (clip) return void pasteClip(clip);
    if (pictures) return void addPictures(pictures, undefined, openGap());
    if (rows) {
      const size = { w: Math.min(12, 2 * rows[0]!.length), h: Math.min(5, 0.4 * rows.length) };
      return insert({ type: 'table', header: true, rows }, size);
    }
    const words = text!.replaceAll('\r\n', '\n').trim();
    const box = emptyBox(words);
    if (box) {
      const now = withWords(shown!, box.id, box.zone === 'title' ? plain(words) : words);
      if (now) setElements(session.doc, shownId!, [now]);
      setFocus({ ids: [box.id], then: 'keys' });
      setSpoken('Pasted.');
      return;
    }
    const long = Math.max(...words.split('\n').map((line) => line.length));
    const w = Math.min(8, Math.max(2, long * 0.1));
    const tall = words
      .split('\n')
      .reduce((n, line) => n + Math.ceil((line.length * 0.1) / w || 1), 0);
    insert({ type: 'text', text: words }, { w, h: Math.min(5, 0.2 + 0.25 * tall) });
  };
  useClipboard({
    copy: () => {
      if (storyline || !model || !shown) return null;
      const elements = picked.length > 0 && !inFilmstrip();
      if (elements) {
        setSpoken('Copied.');
        return copyPicked();
      }
      saidOf(chosen, 'copied');
      const [first, ...more] = slides
        .filter((s) => chosen.includes(s.id))
        .map((slide) => {
          const notes = session.doc.getMap('notes').get(slide.id);
          const words = typeof notes === 'string' ? notes : undefined;
          return copySlide(model, session.path, slide, factsRead(), words);
        });
      return more.length > 0 ? { ...first!, more } : first!;
    },
    cut: guarded(() => {
      if (inFilmstrip()) slideActions.remove(chosen);
      else if (picked.length > 0) {
        const grids = [...drawnAt.current].filter(([, spot]) => spot.grid).map(([id]) => id);
        removeElements(session.doc, shown!, pickedIds, grids);
      }
    }),
    paste,
  });
  useEffect(() => {
    // A file dropped beside the slide would otherwise open in place of the page.
    const hold = (e: DragEvent) => {
      if (e.dataTransfer?.types.includes('Files')) e.preventDefault();
    };
    addEventListener('dragover', hold);
    addEventListener('drop', hold);
    return () => {
      removeEventListener('dragover', hold);
      removeEventListener('drop', hold);
    };
  }, []);
  const adds = useRef(new Map<string, () => void>());
  const adding = (
    id: string,
    title: string,
    keys: string,
    keywords: string[],
    run: () => void,
  ): Command => {
    adds.current.set(id, run);
    return {
      id: `insert.${id}`,
      title,
      group: 'Insert',
      keys,
      keywords: ['insert', 'add', ...keywords],
      enabled: canArrange,
      // In the words of a slide too, such as in the empty box a chart is for.
      whileTyping: (field) => !!field.closest('.dk-editor'),
      run: () => {
        leaveWords();
        // As the slide is with those words on it, which is what the page has drawn by now.
        adds.current.get(id)?.();
      },
    };
  };
  const joined = picked.filter((e) => e.type !== 'connector').map((e) => e.id);
  const inserts: Command[] = [
    adding('text', 'Text', 'Alt-T', ['box', 'words'], () =>
      insert({ type: 'placeholder', text: 'Text' }, { w: 4, h: 0.75 }, 'type'),
    ),
    adding('table', 'Table', 'Alt-Shift-T', ['rows', 'grid'], () =>
      insert(NEW_TABLE, { w: 6, h: 2 }),
    ),
    adding('chart', 'Chart', 'Alt-C', ['graph', 'plot', 'column', 'bar', 'line'], () =>
      insert(NEW_CHART, { w: 6, h: 3.5 }),
    ),
    adding('picture', 'Picture', 'Alt-P', ['image', 'photo'], () => files.current?.click()),
    adding('icon', 'Icon', 'Alt-I', ['symbol'], () => setIcons(true)),
    adding(
      'line',
      joined.length === 2 ? 'Connect with an arrow' : 'Line',
      'Alt-L',
      ['connector', 'arrow'],
      () => insert(newLine(joined, takenBoxes())),
    ),
    ...SHAPES.map(({ shape, title, keys }) =>
      adding(`shape.${shape}`, title, keys, ['shape'], () =>
        insert({ type: 'shape', shape }, { w: 2.5, h: 1.25 }),
      ),
    ),
  ];
  const align = (side: Side, title: string, keys: string): Command => ({
    id: `align.${side}`,
    title,
    group: 'Arrange',
    keys,
    keywords: ['line up'],
    enabled: canArrange && solid > 0,
    run: () => arrange((boxes) => aligned(boxes, side)),
  });
  /** What a person moved out of its row or column, and whether its room there is still empty. */
  const left = picked.filter((e) => movedTo(e));
  const gapOpen = left.some((e) => !movedTo(e)!.closed);
  /** The picked ones stand in rows and columns, where their order is their place. */
  const rowwise = inFlow(picked);
  const reorder = (to: Step, title: string, keys: string): Command => ({
    id: `order.${to}`,
    title,
    group: 'Arrange',
    keys,
    enabled: canArrange && picked.length > 0 && edge(to),
    run: () => reorderElements(session.doc, shown!, pickedIds, to),
  });
  const distribute = (along: 'x' | 'y', title: string, keys: string): Command => ({
    id: `distribute.${along}`,
    title,
    group: 'Arrange',
    keys,
    keywords: ['space', 'even', 'spread'],
    enabled: canArrange && solid > 2,
    run: () => arrange((boxes) => distributed(boxes, along)),
  });
  const [talk, setTalk] = useState<{ place: TalkPlace; presenter?: Window | null } | null>(null);
  // From a slide Claude only suggests, the talk starts at the one before it.
  const upTo = strip.slice(0, strip.findIndex((e) => e.slide === here) + 1);
  const from = upTo.filter((e) => e.n !== null).at(-1)?.slide.id;
  const presents = presentCommands(slides, skipped, from, !!model, setTalk).map(pictured);
  const look = useLook({
    doc: session.doc,
    model,
    sources,
    deck: deck ?? null,
    slides,
    slide: shown,
    label: pack.label,
    editable: canEdit,
    onAdded: onNew,
    onSaid: setSpoken,
    onNote: setNote,
  });
  const exports = exportCommands(exporting.start, editable && slides.length > 0, shownId).map(
    pictured,
  );
  const rename = () => {
    const title = document.querySelector<HTMLInputElement>('.dc-title-field');
    title?.focus();
    title?.select();
  };
  const every: Command[] = [
    {
      id: 'undo',
      title: 'Undo',
      group: 'Edit',
      keys: 'Mod-Z',
      whileTyping: undoes,
      enabled: canEdit && state.canUndo,
      run: () => turn('undo'),
    },
    {
      id: 'redo',
      title: 'Redo',
      group: 'Edit',
      keys: 'Mod-Shift-Z',
      whileTyping: undoes,
      enabled: canEdit && state.canRedo,
      run: () => turn('redo'),
    },
    {
      id: 'undo-claude',
      title: AI_COMMANDS.undo,
      group: 'Edit',
      keys: 'Alt-Z',
      keywords: ['revert', 'back', 'claude'],
      enabled: canEdit && undoable.count > 0,
      run: () => void takeBack(),
    },
    {
      id: 'cut',
      title: 'Cut',
      group: 'Edit',
      keys: 'Mod-X',
      native: true,
      enabled: canArrange && picked.length > 0,
      run: () => document.execCommand('cut'),
    },
    {
      id: 'copy',
      title:
        chosen.length > 1 && picked.length === 0
          ? forSlides('Copy', chosen)
          : picked.length > 0
            ? 'Copy'
            : 'Copy slide',
      group: 'Edit',
      keys: 'Mod-C',
      native: true,
      enabled: !!model && !!shown && !storyline,
      run: () => document.execCommand('copy'),
    },
    {
      id: 'paste',
      title: 'Paste',
      group: 'Edit',
      keys: 'Mod-V',
      native: true,
      enabled: canEdit && !storyline,
      run: () =>
        void readClipboard().then(paste, () =>
          setNote(
            `The browser keeps the clipboard to itself here; press ${formatKeys('Mod-V').join('+')}.`,
          ),
        ),
    },
    {
      id: 'select-all',
      title: 'Select all',
      group: 'Edit',
      keys: 'Mod-A',
      enabled: canArrange && (shown.elements.length > 0 || slides.length > 1),
      run: () => {
        if (inFilmstrip()) pickSlides(listed, shownId!);
        else setFocus({ ids: shown!.elements.map((e) => e.id), then: 'keys' });
      },
    },
    {
      id: 'duplicate',
      title: 'Duplicate',
      group: 'Edit',
      keys: 'Mod-D',
      keywords: ['copy'],
      enabled: canArrange,
      run: () => {
        if (picked.length === 0 || inFilmstrip()) return slideActions.duplicate(chosen);
        // In a row the copy comes next in it.
        const ids = inFlow(picked)
          ? repeated(session.doc, shown!, pickedIds)
          : pasteElements(session.doc, shown!, copyPicked().elements!, [], drawnSpots());
        setFocus({ ids, then: 'keys' });
      },
    },
    ...inserts,
    {
      id: 'group',
      title: 'Group',
      group: 'Arrange',
      keys: 'Mod-G',
      // What stands in rows and columns is held together by them already.
      enabled: canArrange && picked.length > 1 && !picked.some(isFlowing),
      run: () =>
        setFocus({ ids: groupElements(session.doc, model!, shown!, pickedIds), then: 'keys' }),
    },
    {
      id: 'ungroup',
      title: 'Ungroup',
      group: 'Arrange',
      keys: 'Mod-Shift-G',
      // One in a box has no places of its own for its parts, so it stays a group.
      enabled:
        canArrange && !!shown?.elements.some((e) => e.type === 'group' && pickedIds.includes(e.id)),
      run: () =>
        setFocus({ ids: ungroupElements(session.doc, model!, shown!, pickedIds), then: 'keys' }),
    },
    reorder('forward', rowwise ? 'Move one later' : 'Bring forward', 'Mod-]'),
    reorder('backward', rowwise ? 'Move one earlier' : 'Send backward', 'Mod-['),
    reorder('front', rowwise ? 'Move to the end' : 'Bring to front', 'Mod-Shift-]'),
    reorder('back', rowwise ? 'Move to the start' : 'Send to back', 'Mod-Shift-['),
    align('left', 'Align left', 'Alt-Shift-ArrowLeft'),
    align('center', 'Align center', 'Alt-Shift-C'),
    align('right', 'Align right', 'Alt-Shift-ArrowRight'),
    align('top', 'Align top', 'Alt-Shift-ArrowUp'),
    align('middle', 'Align middle', 'Alt-Shift-M'),
    align('bottom', 'Align bottom', 'Alt-Shift-ArrowDown'),
    distribute('x', 'Space out across', 'Alt-Shift-X'),
    distribute('y', 'Space out down', 'Alt-Shift-Y'),
    {
      id: 'put-back',
      title: left.length > 0 ? 'Put back' : 'Put back in the layout',
      group: 'Arrange',
      keys: 'Alt-Shift-0',
      keywords: ['reset', 'position', 'zone'],
      enabled: canArrange && picked.some((e) => isAstray(e, zones)),
      run: () => putBack(session.doc, shown!, pickedIds, zones),
    },
    {
      id: 'close-gap',
      title: gapOpen ? 'Close the gap' : 'Keep the gap',
      group: 'Arrange',
      keys: 'Alt-Shift-9',
      keywords: ['room', 'space', 'fill'],
      enabled: canArrange && left.length > 0,
      run: () => closeGap(session.doc, shown!, pickedIds, gapOpen),
    },
    ...textCommands({
      elements: picked,
      looks,
      theme,
      enabled: canArrange,
      onChange: guarded((elements) => setElements(session.doc, shown!.id, elements)),
    }),
    {
      id: 'slide.next',
      title: 'Next slide',
      group: 'Slides',
      keys: 'PageDown',
      enabled: here !== strip.at(-1)?.slide,
      run: () => go(1),
    },
    {
      id: 'slide.previous',
      title: 'Previous slide',
      group: 'Slides',
      keys: 'PageUp',
      enabled: here !== strip[0]?.slide,
      run: () => go(-1),
    },
    {
      id: 'slide.new',
      title: 'New slide',
      group: 'Slides',
      keys: 'Alt-N',
      keywords: ['add', 'insert'],
      enabled: canEdit,
      whileTyping: true,
      run: () => {
        leaveWords();
        slideActions.add(shownId ?? listed.at(-1) ?? null);
      },
    },
    ...look.commands,
    {
      id: 'slide.duplicate',
      title: chosen.length > 1 ? forSlides('Duplicate', chosen) : 'Duplicate slide',
      group: 'Slides',
      keys: 'Alt-Shift-D',
      keywords: ['copy'],
      enabled: canEdit && !!shownId,
      run: () => slideActions.duplicate(chosen),
    },
    {
      id: 'slide.skip',
      title:
        chosen.length > 1
          ? forSlides(allSkipped ? 'Stop skipping' : 'Skip', chosen)
          : allSkipped
            ? 'Stop skipping slide'
            : 'Skip slide',
      group: 'Slides',
      keys: 'Alt-H',
      keywords: ['hide', 'show'],
      enabled: canEdit && !!shownId,
      run: () => slideActions.skip(chosen, !allSkipped),
    },
    {
      id: 'slide.up',
      whileTyping: inTitle,
      title: chosen.length > 1 ? `Move ${chosen.length} slides up` : 'Move slide up',
      group: 'Slides',
      keys: 'Alt-ArrowUp',
      enabled: canEdit && moves.up !== undefined,
      run: () => slideActions.move(chosen, moves.up!),
    },
    {
      id: 'slide.down',
      whileTyping: inTitle,
      title: chosen.length > 1 ? `Move ${chosen.length} slides down` : 'Move slide down',
      group: 'Slides',
      keys: 'Alt-ArrowDown',
      enabled: canEdit && moves.down !== undefined,
      run: () => slideActions.move(chosen, moves.down!),
    },
    {
      id: 'slide.delete',
      title: chosen.length > 1 ? forSlides('Delete', chosen) : 'Delete slide',
      group: 'Slides',
      keys: 'Alt-Backspace',
      keywords: ['remove'],
      enabled: canEdit && !!shownId,
      run: () => slideActions.remove(chosen),
    },
    ...presents,
    {
      id: 'review',
      title: 'Suggestions and comments',
      group: 'Review',
      keys: REVIEW_KEYS.open,
      keywords: ['review', 'feedback', 'threads', 'claude'],
      enabled: !!deck,
      run: toReview,
    },
    ...reviewCommands({
      enabled: count > 0,
      next: () => step(1),
      previous: () => step(-1),
      canAccept: editable && !!meant && !meant.stale,
      accept: () => settleOne(true),
      canReject: editable && !!meant,
      reject: () => settleOne(false),
      also: { next: ['Alt-PageDown'], previous: ['Alt-PageUp'] },
    }).map((c) => (/accept|reject/.test(c.id) ? { ...c, whileTyping: typedOnSlide } : c)),
    {
      id: 'suggestion.accept-all',
      title: 'Accept all suggestions',
      group: 'Review',
      keys: 'Alt-Shift-Enter',
      enabled: editable && canAccept,
      run: () => settleAll(true),
    },
    {
      id: 'suggestion.reject-all',
      title: 'Reject all suggestions',
      group: 'Review',
      keys: 'Alt-Shift-Backspace',
      enabled: editable && count > 0,
      run: () => settleAll(false),
    },
    {
      id: 'suggestion.compare',
      title: comparing ? 'Show the slide on its own' : 'Compare with the suggestions',
      group: 'Review',
      keys: 'Alt-W',
      keywords: ['before', 'after', 'as suggested'],
      enabled: comparable,
      run: toggleCompare,
    },
    {
      id: 'storyline',
      title: storyline ? 'Back to the slide' : 'Storyline',
      group: 'View',
      keys: 'Alt-S',
      keywords: ['storyline', 'titles', 'outline', 'governing thought'],
      whileTyping: (field) => !!field.closest('.dk-storyline'),
      enabled: !!deck,
      run: toggleStoryline,
    },
    {
      id: 'tweaks',
      title: 'Tweaks',
      group: 'View',
      keys: 'Alt-K',
      keywords: ['knob', 'slider', 'adjust'],
      enabled: canEdit && tweaks.length > 0,
      run: () => inRail('.dk-knob :is(input, select)', (control) => control.focus()),
    },
    {
      id: 'properties',
      title: 'Properties',
      group: 'View',
      keys: 'Alt-Enter',
      keywords: ['colour', 'color', 'font', 'size', 'fill', 'format'],
      enabled: canArrange && picked.length > 0,
      run: () =>
        inRail(
          '.dk-properties :is(select, .dc-color-field, textarea, input:checked, input:not([type="radio"]))',
          (control) => control.focus(),
        ),
    },
    {
      id: 'comment',
      title: 'Comment',
      group: 'View',
      keys: 'Alt-M',
      keywords: ['note', 'feedback', 'thread'],
      enabled: canShow && editable,
      whileTyping: true,
      run: () => compose('comment'),
    },
    {
      id: 'ask',
      title: AI_COMMANDS.ask,
      group: 'View',
      keys: 'Alt-A',
      keywords: ['request', 'question', 'change', 'comment', 'claude'],
      enabled: canShow && editable,
      whileTyping: true,
      run: () => compose('ask'),
    },
    {
      id: 'notes',
      title: noting && !data ? 'Hide speaker notes' : 'Speaker notes',
      group: 'View',
      keys: 'Alt-Shift-N',
      keywords: ['talk', 'script', 'say'],
      enabled: canShow,
      run: toggleNotes,
    },
    {
      id: 'edit-text',
      title: 'Edit text',
      group: 'Edit',
      keys: 'Enter',
      // The stage has the key.
      native: true,
      enabled: canArrange && wordsOf(only) !== null,
      run: () => setFocus({ ids: [only!.id], then: 'type' }),
    },
    {
      id: 'data',
      title: only?.type === 'table' ? 'Edit cells' : 'Edit data',
      group: 'View',
      keys: 'Alt-E',
      keywords: ['numbers', 'rows', 'grid', 'spreadsheet', 'cells'],
      enabled: canShow && hasData(only),
      run: () => openCells(only!.id),
    },
    {
      id: 'zoom.in',
      title: 'Zoom in',
      group: 'View',
      keys: 'Mod-=',
      whileTyping: true,
      enabled: !storyline,
      run: () => zoom.step(1),
    },
    {
      id: 'zoom.out',
      title: 'Zoom out',
      group: 'View',
      keys: 'Mod-Minus',
      whileTyping: true,
      enabled: !storyline,
      run: () => zoom.step(-1),
    },
    {
      id: 'zoom.fit',
      title: 'Zoom to fit',
      group: 'View',
      keys: 'Mod-0',
      whileTyping: true,
      enabled: !storyline,
      run: zoom.fit,
    },
    {
      id: 'zoom.full',
      title: 'Zoom to 100%',
      group: 'View',
      keys: 'Mod-Shift-0',
      whileTyping: true,
      enabled: !storyline,
      run: () => zoom.to(1),
    },
    {
      id: 'deck.rename',
      title: 'Rename this deck',
      group: 'Deck',
      keys: 'F2',
      keywords: ['title', 'name'],
      enabled: canEdit,
      run: () => setTimeout(rename),
    },
    {
      id: 'deck.all',
      title: 'All files',
      group: 'Deck',
      keys: 'Alt-Shift-H',
      keywords: ['home', 'open', 'decks'],
      enabled: true,
      run: () => document.querySelector<HTMLElement>('.dc-breadcrumb-home')?.click(),
    },
    {
      id: 'menu',
      title: 'Command menu',
      group: 'View',
      keys: 'Mod-K',
      whileTyping: true,
      enabled: true,
      run: () => setMenu(true),
    },
    {
      id: 'shortcuts',
      title: 'Keyboard shortcuts',
      group: 'View',
      keys: 'Mod-/',
      keywords: ['keys', 'help'],
      whileTyping: true,
      enabled: true,
      run: () => setSheet(true),
    },
    ...exports,
  ];
  const commands = every.map(pictured);
  const found = foundCommands({
    picked,
    elements: shown?.elements ?? [],
    transition: (shown?.transition as { kind?: string } | undefined)?.kind ?? 'none',
    enabled: canArrange,
    onField: (label, on) => {
      if (picked.length === 0) flushSync(() => setFocus({ ids: [on.id], then: 'keys' }));
      inRail('.dk-properties', () => {
        const control = controlOf(label);
        control?.focus();
        control?.scrollIntoView({ block: 'nearest' });
      });
    },
    onKind: guarded((chart, kind) => {
      const fields = asKind(chart, kind);
      setElements(session.doc, shown!.id, [withFields(chart, fields)]);
      if (asksMore(chart, kind)) openCells(chart.id);
    }),
    onChart: (kind) => insert(newChart(kind), { w: 6, h: 3.5 }),
    onTransition: guarded((kind) => {
      setTransition(session.doc, shown!.id, kind);
      setSpoken('Transition changed.');
    }),
    onDeck: () => void newDeck('Untitled deck').catch((e: Error) => setNote(e.message)),
  });
  useCommandKeys(commands);
  const called = (...ids: string[]) => commands.filter((c) => ids.includes(c.id));
  const command = (id: string): Command => {
    const one = commands.find((c) => c.id === id);
    if (!one) throw new Error(`There is no command ${id}`);
    return one;
  };
  const starting = (id: string) => commands.filter((c) => c.id.startsWith(id));
  /** What the one empty box that is selected can hold besides words, when it has the room. */
  const fill =
    gap && !doing && onlyPlace && hasRoom(onlyPlace)
      ? called('insert.chart', 'insert.table', 'insert.picture')
      : [];
  /** What can be done to the selection. The stage has the Delete key, so it is no command. */
  const forPicked: MenuEntry[][] = [
    called('cut', 'copy', 'paste', 'duplicate'),
    [
      pictured({ id: 'order', title: 'Order', within: [starting('order.')] }),
      pictured({
        id: 'align.left',
        title: 'Line up',
        within: [starting('align.'), starting('distribute.')],
      }),
      ...called('group', 'ungroup', 'put-back', 'close-gap').filter((c) => c.enabled),
    ],
    [
      pictured({
        id: 'delete',
        title: 'Delete',
        group: 'Edit',
        keys: 'Delete',
        enabled: canArrange && picked.length > 0,
        run: () => removeElements(session.doc, shown!, pickedIds),
      }),
    ],
  ];
  /** For the slides picked in the filmstrip, where nothing on the slide is meant. */
  const cutSlides = pictured({
    id: 'cut',
    title: chosen.length > 1 ? forSlides('Cut', chosen) : 'Cut slide',
    group: 'Edit',
    keys: 'Mod-X',
    enabled: canEdit && !!model && !storyline,
    // The browser cuts nothing where nothing can be typed.
    run: () => {
      if (document.execCommand('copy')) slideActions.remove(chosen);
    },
  });
  const aboutSlide = called('comment', 'ask').map((c) => ({
    ...c,
    run: () => {
      // At once, as the comment begins on what is selected.
      flushSync(() => {
        setQuote(null);
        setPart(null);
        setSelected([]);
      });
      setFocus({ ids: [] });
      c.run();
    },
  }));
  const forSlide: MenuEntry[][] = [
    called('paste', 'select-all'),
    called('slide.new', 'slide.layout', 'slide.duplicate', 'slide.skip'),
    called('slide.boxes').filter((c) => c.enabled),
    called('comment', 'ask'),
    called('slide.delete'),
  ];
  /** Where nothing on the page has a menu of its own. */
  const forPage: Command[][] = [
    called('undo', 'redo'),
    called('slide.new', 'slide.new.layout'),
    called('comment', 'ask'),
    called('storyline', 'menu', 'shortcuts'),
  ];
  // What is selected by then: a menu can still be closing when the person selects something else.
  const latestPicked = useRef(pickedIds);
  latestPicked.current = pickedIds;
  const latestPart = useRef(part);
  latestPart.current = part;
  const backToSlide = () =>
    setFocus({ ids: latestPicked.current, then: 'keys', part: latestPart.current?.id });
  // A button that turns off once there is nothing left to undo would take the keys with it.
  const turned = useRef<HTMLButtonElement | null>(null);
  const fromBar = (c: Command): Command => ({
    ...c,
    run: () => {
      const at = document.activeElement;
      if (at instanceof HTMLButtonElement) turned.current = at;
      c.run();
    },
  });
  useEffect(() => {
    const button = turned.current;
    if (!button || (button.isConnected && !button.disabled)) return;
    turned.current = null;
    const at = document.activeElement;
    if (at && at !== button && at !== document.body) return;
    if (storyline) focusStoryline();
    else backToSlide();
  });

  // The comments of every slide shown so far stay mounted, hidden, so words typed in one are still
  // there when the person comes back to it.
  const [visited, setVisited] = useState<string[]>([]);
  useEffect(() => {
    if (!shownId) return;
    keepOpen(session.path, shownId);
    setVisited((v) => (v.includes(shownId) ? v : [...v, shownId]));
  }, [shownId, session]);
  const railSlides = slides.filter((s) => s === shown || visited.includes(s.id));
  const select = useCallback((ids: string[]) => {
    setSelected(ids);
    // Words picked earlier belong to that element only.
    setQuote((q) => (q && ids.length === 1 && ids[0] === q.element ? q : null));
  }, []);
  const hereId = here?.id;
  const order = strip.map((e) => e.slide.id).join(' ');
  useEffect(() => {
    if (!hereId) return;
    places.current = order.split(' ');
    // Unless the person has gone on to another slide since this was drawn.
    setOpened((now) => (now === current ? hereId : now));
  }, [hereId, order, current]);
  useEffect(() => {
    // On a slide Claude only suggests, nothing is selected yet, but Claude knows which one it is.
    if (hereId)
      session.setSelection(
        hereId,
        shownId ? selected : [],
        shownId ? quote?.text : '',
        (shownId && part) || undefined,
      );
  }, [session, hereId, shownId, selected, quote, part]);

  const openThreads = state.threads.filter((t) => t.status !== 'resolved');
  const commented = new Map<string, number>();
  for (const { anchor } of openThreads)
    commented.set(anchor.slide, (commented.get(anchor.slide) ?? 0) + 1);
  const marks = openThreads.filter((t) => t.anchor.slide === shownId).map(markOf);
  const asksClaude = openThreads.some((t) => waitsOnClaude(t) && !seenByClaude(t, state.read));
  const listening = useListening(session.path, asksClaude);
  const waiting = onSlide.length + onDeck.length + marks.length;

  return (
    <TooltipProvider>
      <PageMenu groups={forPage}>
        <CanvasShell
          typing={quiet}
          width="wide"
          mainId="dk-stage"
          skipLabel="Skip to the slide"
          offline={state.connection !== 'connected' || state.saving === 'late'}
        >
          <CanvasBar
            title={
              <Typing value={deck?.title ?? session.path}>
                <TitleField
                  label="Deck"
                  homeLabel="All files"
                  homeHref={allFiles}
                  title={deck?.title ?? session.path}
                  editable={canEdit}
                  onRename={guarded((title) => renameDeck(session.doc, title))}
                />
              </Typing>
            }
            insert={<InsertMenu commands={inserts} disabled={!canArrange} />}
            undo={fromBar(command('undo'))}
            redo={fromBar(command('redo'))}
            own={{
              show: <BarOwn command={{ ...command('storyline'), title: 'Storyline' }} />,
              entries: [[{ ...command('storyline'), title: 'Storyline' }]],
            }}
            claude={{
              ask: command('ask'),
              undo: command('undo-claude'),
              mode: {
                value: deck?.mode ?? 'auto',
                says: MODES,
                disabled: !canEdit,
                onChange: guarded((mode) => setMode(session.doc, mode)),
              },
              hears: listening === null ? undefined : { listening },
            }}
            review={{
              suggestions: count,
              comments: openThreads.length,
              open: inPanel ? details : undefined,
              panel: 'dk-details',
              toggle: command('review'),
              groups: [
                called(
                  'suggestion.next',
                  'suggestion.previous',
                  'suggestion.accept',
                  'suggestion.reject',
                ),
                called('suggestion.accept-all', 'suggestion.reject-all', 'suggestion.compare'),
              ],
              state: {
                value: deck?.review === 'inReview' ? 'in-review' : (deck?.review ?? 'draft'),
                disabled: !canEdit,
                onChange: guarded((to) =>
                  setReview(session.doc, to === 'in-review' ? 'inReview' : to),
                ),
              },
            }}
            view={[called('notes', 'properties', 'tweaks'), starting('zoom.')]}
            commandMenu={command('menu')}
            shortcuts={command('shortcuts')}
            present={presents}
            exports={{
              groups: [exports.slice(0, 4), exports.slice(4)],
              disabled: !exports[0]!.enabled,
            }}
            saved={{ state: pill, word: WORDS[pill] }}
          />
          <ConnectionNoticeSlot>
            {state.connection === 'offline' && (
              <ConnectionNotice tone="offline">
                The canvas has stopped. Your deck stays here, and is saved once it is back.
                {held && ' The other files open then too.'}
              </ConnectionNotice>
            )}
            {editable && state.saving === 'late' && (
              <ConnectionNotice tone="offline">
                Your last changes are not saved yet. The canvas keeps trying, so keep this page
                open.
              </ConnectionNotice>
            )}
          </ConnectionNoticeSlot>
          <CanvasBody>
            <Rail side="left" label="Slides">
              {model && (
                <Filmstrip
                  model={model}
                  sources={sources}
                  strip={strip}
                  current={here?.id}
                  picked={ghost ? [] : chosen}
                  skipped={deck?.skipped ?? []}
                  flagged={flagged}
                  claude={state.claude?.slide}
                  editable={canEdit}
                  onOpen={setCurrent}
                  onPick={pickSlides}
                  commented={commented}
                  besides={{ clipboard: [cutSlides, ...called('copy', 'paste')], talk: aboutSlide }}
                  onLayout={called('slide.new.layout')[0]!}
                  actions={slideActions}
                />
              )}
            </Rail>
            <div className="dk-center">
              <ContextMenu
                label={picked.length > 0 ? 'What is selected' : 'This slide'}
                groups={
                  picked.length > 0
                    ? [
                        ...(fill.length > 0 ? [fill] : []),
                        forPicked[0]!,
                        called('edit-text', 'data').filter((c) => c.enabled),
                        forPicked[1]!,
                        called('comment', 'ask').filter((c) => c.enabled),
                        ...forPicked.slice(2),
                      ]
                    : forSlide
                }
                disabled={!canShow}
                onClosed={backToSlide}
              >
                <main
                  id="dk-stage"
                  className="dk-stage"
                  ref={stage}
                  tabIndex={-1}
                  data-pair={comparing || undefined}
                  data-room={room || undefined}
                  // What is done next is about the open slide alone.
                  onPointerDownCapture={() => setAmong([])}
                  onPointerDown={(e) => {
                    // Beside the slide is a way to let go of what is selected, also for the menu.
                    const { target, currentTarget: stage, nativeEvent: at } = e;
                    const bar = at.offsetX > stage.clientWidth || at.offsetY > stage.clientHeight;
                    if (target === stage && !bar && picked.length > 0) setFocus({ ids: [] });
                  }}
                  style={{ '--dk-zoom': zoom.chosen ?? undefined } as CSSProperties}
                  data-zoomed={zoom.chosen !== null || undefined}
                >
                  {problem && <p className="dk-empty">{problem}</p>}
                  {(!state.synced || !model) && !problem && !(shown && model) && (
                    <div className="dk-opening" role="status">
                      <span className="dc-sr-only">Opening the deck.</span>
                    </div>
                  )}
                  {!storyline && model && canEdit && strip.length === 0 && (
                    <NoSlides commands={called('slide.new', 'slide.new.layout')} />
                  )}
                  {storyline && deck && (
                    <Storyline
                      thought={deck.thought ?? ''}
                      slides={slides}
                      current={shownId}
                      skipped={skipped}
                      editable={canEdit}
                      onOpen={setCurrent}
                      unsaved={unsaved}
                      onLeave={toggleStoryline}
                      onThought={(text, step) => saveLine(null, text, step)}
                      onTitle={(slide, text, step) => saveLine(slide.id, text, step)}
                      actions={slideActions}
                    />
                  )}
                  {!storyline && model && shown && (
                    <Stage
                      doc={session.doc}
                      model={model}
                      sources={sources}
                      slide={onSlideNow!}
                      label={`Slide ${n} of ${slides.length}`}
                      editable={editable}
                      onWords={(element, text, cell) =>
                        setHeldWords((all) => {
                          const table = findElement(shown.elements, element);
                          const from = saidIn(table, cell);
                          const names = cell && table && namesOf(table);
                          const same = (w: Words) =>
                            w.slide === shown.id &&
                            w.element === element &&
                            w.cell?.row === cell?.row &&
                            w.cell?.column === cell?.column;
                          return [
                            ...all.filter((w) => !same(w)),
                            { slide: shown.id, element, cell, names, text, from },
                          ];
                        })
                      }
                      onSelect={select}
                      onPlaces={setPlaces}
                      onType={setQuiet}
                      onDoing={setDoing}
                      focus={focus}
                      claude={
                        state.claude?.slide === shown.id ? (state.claude.elements ?? []) : undefined
                      }
                      marks={marks}
                      onMark={(thread) =>
                        inRail(`[data-thread="${thread}"]`, () => setAsked({ thread }))
                      }
                      markMenu={(thread) => {
                        const t = openThreads.find((t) => t.id === thread);
                        if (!t) return [];
                        const reply = () =>
                          inRail(`[data-thread="${thread}"]`, () => setAsked({ thread }));
                        return threadMenu(session.doc, t, { editable, reply });
                      }}
                      onPart={setPart}
                      onLabel={(element, label, text, was) =>
                        relabel({ slide: shown.id, element, label }, text, was)
                      }
                      onOpen={(id, cell) => {
                        if (hasData(findElement(shown.elements, id))) openCells(id, cell);
                      }}
                      onQuote={setQuote}
                      onSpeak={setSpoken}
                      onPictures={(dropped, at, fills) =>
                        void addPictures(pictureFiles(dropped), at, fills)
                      }
                    />
                  )}
                  {!storyline && model && shown && canEdit && shown.elements.length === 0 && (
                    <EmptySlide commands={[...called('slide.boxes'), ...called('slide.layout')]} />
                  )}
                  {comparing && model && shown && suggested && (
                    <Suggested
                      model={model}
                      sources={sources}
                      was={shown}
                      meant={meant?.key}
                      slide={suggested}
                      label={`Slide ${n} as suggested`}
                    />
                  )}
                  {!storyline && suggested === null && (
                    <p className="dk-suggested">{THE_AI_FIRST} suggests removing this slide.</p>
                  )}
                  {!storyline && model && ghost && (
                    <figure className="dk-suggested">
                      <figcaption>A slide {THE_AI} suggests adding</figcaption>
                      <SlideView
                        model={model}
                        sources={sources}
                        slide={ghost}
                        width={1280}
                        label="Suggested slide"
                      />
                    </figure>
                  )}
                </main>
              </ContextMenu>
              {canShow && canEdit && !started && !data && !noting && onlyCover && count === 0 && (
                <Starter
                  commands={called('slide.new.layout', 'storyline', 'ask')}
                  onClose={() => {
                    rememberClosed(session.path);
                    setStarted(true);
                  }}
                />
              )}
              {theme && canArrange && picked.length > 0 && doing !== 'moving' && !talk && (
                <SelectionBar
                  key={pickedIds.join(' ')}
                  elements={picked}
                  looks={looks}
                  zones={layoutZones}
                  theme={theme}
                  typing={doing === 'typing'}
                  editable={canEdit}
                  data={!data ? called('data')[0] : undefined}
                  fill={fill}
                  over={over}
                  arrange={[starting('align.'), starting('distribute.')]}
                  group={called('group')[0]!}
                  left={left.length > 0 ? called('put-back', 'close-gap') : []}
                  more={forPicked}
                  onChange={guarded((elements) => setElements(session.doc, shown!.id, elements))}
                  onComment={() => compose('comment')}
                  onAsk={() => compose('ask')}
                  onDone={backToSlide}
                />
              )}
              {data && (
                <DataGrid
                  key={`${shown!.id} ${data.id}`}
                  element={data}
                  sources={sources}
                  editable={canEdit}
                  start={cells!.start}
                  onChange={guarded((element, step) =>
                    setElements(session.doc, shown!.id, [withInner(only!, element)], step),
                  )}
                  onDone={() => {
                    setCells(null);
                    setFocus({ ids: pickedIds, then: 'keys' });
                  }}
                />
              )}
              {noting && canShow && !data && (
                <Notes
                  key={shown!.id}
                  notes={heldNotes.get(shown!.id)?.text ?? notesOf(shown!.id)}
                  readOnly={!state.synced}
                  onChange={(text, from, step) => saveNotes(shown!.id, text, from, step)}
                  onDone={() => setFocus({ ids: pickedIds, then: 'keys' })}
                />
              )}
            </div>
            <RightRail
              waiting={waiting}
              open={details}
              onOpen={setDetails}
              onClosed={backToSlide}
              notes={
                <>
                  <p className="dk-note" role="status">
                    {note}
                  </p>
                  {pack.problem && <p className="dk-note">{pack.problem}</p>}
                </>
              }
            >
              {theme && !storyline && picked.length > 0 && (
                <Properties
                  elements={picked}
                  typing={doing === 'typing'}
                  looks={looks}
                  zones={layoutZones}
                  theme={theme}
                  place={shaped ? spots.get(only!.id)?.drawn : (onlyPlace ?? severalPlace)}
                  shaped={shaped}
                  tall={only?.type === 'table' ? spots.get(only.id)?.drawn.h : undefined}
                  editable={canEdit}
                  onChange={guarded((elements) => setElements(session.doc, shown!.id, elements))}
                  onPlace={only ? move : moveSeveral}
                  ends={
                    only?.type === 'connector'
                      ? {
                          at: (side) => followed(only, side),
                          options: (side) =>
                            joinable(model ? drawnPart(shown!, model) : shown!, only, side),
                          onChange: guarded((side, id) => {
                            const line = drawnLines.current.get(only.id);
                            const point = side === 'from' ? line?.[0] : line?.at(-1);
                            const to = id ?? (point && { x: point[0], y: point[1] });
                            if (to) setElements(session.doc, shown!.id, [ended(only, side, to)]);
                          }),
                        }
                      : undefined
                  }
                  onDone={() => {
                    setDetails(false);
                    setFocus({ ids: pickedIds, then: 'keys' });
                  }}
                  onData={hasData(only) && !data ? () => openCells(only!.id) : undefined}
                  fill={fill}
                />
              )}
              {canShow && picked.length === 0 && look.section}
              {canShow && (
                <Presenting
                  slide={shown}
                  drawn={model ? drawnPart(shown, model) : shown}
                  picked={picked}
                  editable={canEdit}
                  onTransition={guarded((kind) => setTransition(session.doc, shown.id, kind))}
                  onChange={guarded((elements) => setElements(session.doc, shown.id, elements))}
                />
              )}
              {tweaks.length > 0 && (
                <Tweaks
                  tweaks={tweaks}
                  slides={listed}
                  editable={canEdit}
                  onMove={guarded(moveTweak)}
                  onRemove={guarded((id) => {
                    person(session.doc, () =>
                      writeTweaks((list) => list.filter((t) => t.id !== id)),
                    );
                    setSpoken('Tweak removed. The slides stay as they are.');
                  })}
                />
              )}
              <Suggestions
                title="Suggestions on this slide"
                suggestions={onSlide}
                reviews={reviews}
                meant={meant?.id}
                order={deck?.slides ?? []}
                editable={editable}
                onSettle={settleThem}
                onDone={backToSlide}
              />
              <Suggestions
                title="Suggestions for the deck"
                suggestions={onDeck}
                reviews={reviews}
                meant={meant?.id}
                order={deck?.slides ?? []}
                editable={editable}
                onSettle={settleThem}
                onDone={backToSlide}
              />
              {railSlides.map((s) => (
                <Comments
                  key={s.id}
                  hidden={s !== shown}
                  doc={session.doc}
                  slide={s}
                  threads={state.threads}
                  read={state.read}
                  listening={listening !== false}
                  said={saidPlainly}
                  selected={s === shown ? selected : []}
                  quote={s === shown ? quote : null}
                  part={s === shown ? part : null}
                  editable={editable}
                  asked={s === shown ? asked : null}
                  onFocusThread={(ids, part) => {
                    // On a phone the panel is over what the thread is about.
                    if (ids.length > 0 && window.innerWidth <= 640) setDetails(false);
                    setFocus({ ids, part });
                  }}
                  onQuoteUsed={() => setQuote(null)}
                  onDone={backToSlide}
                />
              ))}
            </RightRail>
          </CanvasBody>
          {count > 0 && (
            <ReviewBar
              count={
                (meant ? `${changes.indexOf(meant) + 1} of ` : '') +
                (count === 1 ? '1 suggestion' : `${count} suggestions`)
              }
              onPrevious={() => step(-1)}
              onNext={() => step(1)}
            >
              {comparable && (
                <Button
                  size="sm"
                  variant="ghost"
                  className="dk-compare"
                  aria-pressed={comparing}
                  onClick={toggleCompare}
                >
                  Compare
                </Button>
              )}
              <Button
                size="sm"
                variant="primary"
                disabled={!editable || !canAccept}
                onClick={() => settleAll(true)}
              >
                Accept all
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={!editable}
                onClick={() => settleAll(false)}
              >
                Reject all
              </Button>
            </ReviewBar>
          )}
          {look.dialog}
          {icons && model && (
            <IconPicker
              model={model}
              onPick={(icon) => insert({ type: 'icon', icon }, { w: 1, h: 1 })}
              onClose={() => setIcons(false)}
            />
          )}
          <input
            ref={files}
            type="file"
            accept="image/png,image/jpeg,image/svg+xml,image/gif,image/webp"
            multiple
            hidden
            aria-label="Pictures to add"
            onChange={(e) => {
              const list = [...(e.target.files ?? [])];
              e.target.value = '';
              void addPictures(list, undefined, openGap());
            }}
          />
          {talk && model && (
            <Player
              model={model}
              sources={sources}
              slides={onScreen(slides, skipped, model)}
              start={talk.place}
              presenter={talk.presenter}
              onSlide={setCurrent}
              onEnd={() => setTalk(null)}
            />
          )}
          <ExportCard
            doc={session.doc}
            phase={exporting.phase}
            slides={slides}
            onSlide={setCurrent}
            onClose={exporting.close}
            onLost={backToSlide}
            covered={details}
          />
          <CommandMenu
            commands={commands.filter((c) => c.id !== 'menu')}
            more={[...themes, ...found.map(pictured)]}
            files={projectFiles}
            open={menu}
            onOpenChange={setMenu}
          />
          <ShortcutSheet
            commands={commands}
            more={[['On the slide', ON_SLIDE]]}
            open={sheet}
            onOpenChange={setSheet}
          />
          <p className="dc-sr-only" role="status" aria-label="What changed">
            <span key={spoken.n}>{spoken.words}</span>
          </p>
          <StatusBarShell>
            <ClaudeStatus status={state.claude?.status} />
            <StatusGroup>
              {n > 0 && <span>{`Slide ${n} of ${slides.length}`}</span>}
              {canShow && (
                <Tooltip content="Speaker notes" shortcut="Alt-Shift-N" side="top">
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-pressed={noting && !data}
                    onClick={toggleNotes}
                  >
                    {state.notes.has(shown.id) ? 'Notes' : 'Add notes'}
                  </Button>
                </Tooltip>
              )}
              {!storyline && here && <ZoomControl zoom={zoom} />}
            </StatusGroup>
          </StatusBarShell>
        </CanvasShell>
      </PageMenu>
    </TooltipProvider>
  );
}

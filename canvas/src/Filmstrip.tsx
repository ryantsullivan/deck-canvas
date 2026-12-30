import {
  memo,
  useEffect,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactElement,
  type RefObject,
} from 'react';
import { DropdownMenu } from 'radix-ui';
import { Button, CommandItems, ContextMenu, IconButton, Menu, THE_AI_FIRST } from '@canvas/design';
import { LayoutTemplate, MessageSquare, MoreHorizontal, Plus } from '@canvas/design/icons';
import { pictured, type Command } from './commands';
import type { Slide } from './deck';
import type { Model } from './model';
import type { Sources } from './sources';
import { stepsFor } from './slides';
import { useLines } from './talkSlides';
import { SlideThumb } from './SlideView';

/** One place in the strip: a slide of the deck with its number, or one Claude suggests adding. */
export interface Place {
  slide: Slide;
  n: number | null;
}

/** What a person does to one slide or several, each as one step of undo. */
export interface SlideActions {
  add: (after: string | null) => void;
  duplicate: (ids: string[]) => void;
  /** Put slides right after another, or first. */
  move: (ids: string[], after: string | null) => void;
  skip: (ids: string[], skip: boolean) => void;
  remove: (ids: string[]) => void;
}

/** "Delete" for one slide, and "Delete 3 slides" for more. */
export const forSlides = (title: string, ids: string[]) =>
  ids.length > 1 ? `${title} ${ids.length} slides` : title;

const DRAGGED = 'application/x-deck-slide';

/** What follows the pointer when several slides are dragged: how many they are. */
function counted(e: DragEvent, many: number) {
  const badge = document.createElement('div');
  badge.className = 'dk-dragged';
  badge.textContent = `${many} slides`;
  document.body.append(badge);
  e.dataTransfer.setDragImage(badge, -8, -8);
  // The browser has its picture once this event is over.
  setTimeout(() => badge.remove());
}

/**
 * Dragging slides to a new place in a list of them, and where they would land. `together` is what
 * goes along with the one that is dragged.
 */
export function useSlideDrag(
  deck: string[],
  move: SlideActions['move'],
  together: (id: string) => string[] = (id) => [id],
) {
  const [dragging, setDragging] = useState<string | null>(null);
  /** The slide they would go after; null for the start of the deck. */
  const [target, setTarget] = useState<string | null | undefined>(undefined);
  const stop = () => {
    setDragging(null);
    setTarget(undefined);
  };
  return {
    /** For the list. */
    list: {
      onDragOver: (e: DragEvent) => dragging && e.preventDefault(),
      onDrop: (e: DragEvent) => {
        // Words dropped into a field of the list are the field's own.
        if (!dragging) return;
        e.preventDefault();
        if (target !== undefined) move(together(dragging), target);
        stop();
      },
    },
    /** For what is picked up. */
    handle: (id: string) => ({
      draggable: true,
      onDragStart: (e: DragEvent) => {
        e.dataTransfer.setData(DRAGGED, id);
        e.dataTransfer.effectAllowed = 'move';
        const many = together(id).length;
        if (many > 1) counted(e, many);
        setDragging(id);
      },
      onDragEnd: stop,
    }),
    /** For each slide's row. */
    over: (e: DragEvent, id: string) => {
      if (!dragging) return;
      e.preventDefault();
      const r = e.currentTarget.getBoundingClientRect();
      // In a narrow window the slides are side by side.
      const across = getComputedStyle(e.currentTarget.parentElement!).gridAutoFlow === 'column';
      const after = across ? e.clientX > r.left + r.width / 2 : e.clientY > r.top + r.height / 2;
      setTarget(after ? id : (deck[deck.indexOf(id) - 1] ?? null));
    },
    /** The side of a row the dragged slide would land on. */
    mark: (id: string) =>
      target === id ? 'after' : target === null && id === deck[0] ? 'before' : undefined,
  };
}

/** What a person can do to a slide of the deck, or to it and the others picked with it. */
interface About {
  n: number;
  id: string;
  /** All of them, in the order of the deck. */
  ids: string[];
  deck: string[];
  skipped: boolean;
  editable: boolean;
  actions: SlideActions;
  /** The slide is the open one, which the keys are for. */
  current: boolean;
}

const nameOf = ({ n, ids }: About) => (ids.length > 1 ? `${ids.length} slides` : `Slide ${n}`);

/** What a right-click has besides, for the open slide, which the pressed one is by the time it runs. */
export interface Besides {
  /** Cut, copy and paste. */
  clipboard: Command[];
  /** Begin a comment on it, or ask Claude about it. */
  talk: Command[];
}

function slideCommands(
  { id, ids, deck, skipped, editable, actions, current }: About,
  besides?: Besides,
): Command[][] {
  const { up, down } = stepsFor(deck, ids);
  const command = (name: string, title: string, keys: string, run: () => void, enabled = true) =>
    pictured({
      id: `slide.${name}`,
      title,
      group: 'Slides',
      keys: current ? keys : '',
      enabled: editable && enabled,
      run,
    });
  const duplicate = command('duplicate', forSlides('Duplicate', ids), 'Alt-Shift-D', () =>
    actions.duplicate(ids),
  );
  return [
    ...(besides ? [[...besides.clipboard, duplicate]] : []),
    [
      command('new', 'New slide after', 'Alt-N', () => actions.add(ids.at(-1) ?? id)),
      ...(besides ? [] : [duplicate]),
      command(
        skipped ? 'unskip' : 'skip',
        skipped ? 'Stop skipping slide' : 'Skip slide',
        'Alt-H',
        () => actions.skip(ids, !skipped),
      ),
    ],
    [
      command('up', 'Move up', 'Alt-ArrowUp', () => actions.move(ids, up!), up !== undefined),
      command(
        'down',
        'Move down',
        'Alt-ArrowDown',
        () => actions.move(ids, down!),
        down !== undefined,
      ),
    ],
    ...(besides ? [besides.talk] : []),
    [command('delete', forSlides('Delete', ids), 'Alt-Backspace', () => actions.remove(ids))],
  ];
}

/** The commands of a menu, which are only worked out once it is open. */
function Items({
  groups,
  onChoose,
}: {
  groups: () => Command[][];
  onChoose: (c: Command) => void;
}) {
  return <CommandItems menu={DropdownMenu} groups={groups()} onChoose={onChoose} />;
}

/** The button with what can be done to a slide. */
export function SlideMenu({
  tabbable = true,
  latest,
  ...about
}: About & {
  /** Whether Tab stops at it. */
  tabbable?: boolean;
  /** How things stand when it opens, where this is not drawn again at every change. */
  latest?: () => About;
}) {
  // Runs once the menu has closed and given focus back, so an action can move focus itself.
  const chosen = useRef<Command | null>(null);
  return (
    <Menu
      align="start"
      label={nameOf(about)}
      trigger={
        <IconButton
          label={`Actions for slide ${about.n}`}
          size="sm"
          disabled={!about.editable}
          tabIndex={tabbable ? 0 : -1}
          onFocus={() => {
            if (chosen.current) setTimeout(chosen.current.run);
            chosen.current = null;
          }}
        >
          <MoreHorizontal size={14} aria-hidden="true" />
        </IconButton>
      }
    >
      <Items
        groups={() => slideCommands(latest?.() ?? about)}
        onChoose={(c) => (chosen.current = c)}
      />
    </Menu>
  );
}

/** The same behind a right-click on what stands for the slide. */
export function SlidePress({
  children,
  besides,
  onOpen,
  onClosed,
  ...about
}: About & {
  children: ReactElement;
  besides?: Besides;
  onOpen: () => void;
  onClosed: () => void;
}) {
  return (
    <ContextMenu
      label={nameOf(about)}
      groups={slideCommands(about, besides)}
      disabled={!about.editable}
      onOpen={onOpen}
      onClosed={onClosed}
    >
      {children}
    </ContextMenu>
  );
}

/** What the rows of the strip read when something is done to them, as it stands then. */
interface Now {
  along: (id: string) => string[];
  deck: string[];
  skipped: string[];
  editable: boolean;
  actions: SlideActions;
  current: string | undefined;
  besides: Besides;
  onPick: (ids: string[], open: string) => void;
  press: (e: MouseEvent, id: string) => void;
  go: (e: KeyboardEvent, id: string) => void;
  drag: ReturnType<typeof useSlideDrag>;
  /** Gives the open slide the keys. */
  back: () => void;
}

/**
 * One slide of the strip. It is drawn again only when something it shows changes, so that a change to
 * one slide of a long deck costs no more than in a short one; what it does is read from `now`.
 */
const Row = memo(function Row({
  now,
  model,
  sources,
  slide,
  n,
  title,
  skip,
  flag,
  comments,
  claude,
  open,
  picked,
  together,
  stop,
  editable,
  mark,
}: {
  now: RefObject<Now>;
  model: Model;
  sources: Sources;
  slide: Slide;
  n: number | null;
  title: string;
  skip: boolean;
  /** It has open suggestions. */
  flag: boolean;
  comments: number;
  /** Claude works on it. */
  claude: boolean;
  open: boolean;
  /** It is one of several that are picked. */
  picked: boolean;
  /** How many slides what is done to it is done to. */
  together: number;
  stop: boolean;
  editable: boolean;
  mark: 'after' | 'before' | undefined;
}) {
  // Drawn again as its menu opens, for what can be done then.
  const [, setOpened] = useState({});
  const { id } = slide;
  const suggested = n === null;
  const about = (): About => {
    const { along, deck, skipped, editable, actions, current } = now.current;
    const ids = along(id);
    return {
      n: n ?? 0,
      id,
      ids,
      deck,
      skipped: ids.every((s) => skipped.includes(s)),
      editable,
      actions,
      current: ids.includes(current ?? ''),
    };
  };
  const row = (
    <li
      data-drop={mark}
      onDragOver={suggested ? undefined : (e) => now.current.drag.over(e, id)}
      data-skipped={skip || undefined}
    >
      <button
        type="button"
        className="dk-thumb"
        data-suggested={suggested || undefined}
        data-claude={claude || undefined}
        aria-current={open || undefined}
        data-picked={picked || undefined}
        {...(editable && !suggested
          ? {
              draggable: true,
              onDragStart: (e: DragEvent) => now.current.drag.handle(id).onDragStart(e),
              onDragEnd: () => now.current.drag.handle(id).onDragEnd(),
            }
          : {})}
        tabIndex={stop ? 0 : -1}
        onClick={(e) => now.current.press(e, id)}
        onKeyDown={(e) => now.current.go(e, id)}
      >
        <span className="dk-thumb-n" aria-hidden="true">
          {n ?? '+'}
          {flag && <span className="dk-thumb-dot" aria-hidden="true" />}
          {comments > 0 && (
            <span className="dk-thumb-said">
              <MessageSquare size={11} />
              {comments > 1 && comments}
            </span>
          )}
        </span>
        {/* Its name as text: the words in the picture are not a label. */}
        <span className="dc-sr-only">
          {suggested
            ? 'Suggested slide'
            : [
                `Slide ${n}`,
                picked && 'selected',
                skip && 'skipped',
                flag && 'with suggestions',
                comments > 0 && (comments === 1 ? '1 comment' : `${comments} comments`),
                claude && `${THE_AI_FIRST} is working here`,
              ]
                .filter(Boolean)
                .join(', ') + (title && `: ${title}`)}
        </span>
        <SlideThumb model={model} sources={sources} slide={slide} width={192} />
      </button>
      {!suggested && (
        <div className="dk-thumb-menu">
          <SlideMenu tabbable={stop} latest={about} {...about()} />
        </div>
      )}
    </li>
  );
  if (suggested) return row;
  return (
    <SlidePress
      {...about()}
      besides={now.current.besides}
      onOpen={() => {
        setOpened({});
        now.current.onPick(now.current.along(id), id);
      }}
      onClosed={() => now.current.back()}
    >
      {row}
    </SlidePress>
  );
});

/**
 * The slides in order. Click one to open it, drag it to move it, and use its menu (or the keys the
 * command menu lists) to copy, skip or remove it. Shift and Control pick more of them, for all of
 * that at once. A skipped slide stays in the strip, faded.
 */
export function Filmstrip({
  model,
  sources,
  strip,
  current,
  picked,
  skipped,
  flagged,
  commented,
  claude,
  editable,
  onOpen,
  onPick,
  besides,
  onLayout,
  actions,
}: {
  model: Model;
  sources: Sources;
  strip: Place[];
  current: string | undefined;
  /** The slides picked, in the order of the deck, with the open one among them. */
  picked: string[];
  skipped: string[];
  /** Slides with open suggestions. */
  flagged: Set<string>;
  /** How many open comments each slide has. */
  commented: Map<string, number>;
  /** The slide Claude is working on. */
  claude?: string | null;
  editable: boolean;
  onOpen: (id: string) => void;
  /** Pick these slides, and open one of them. */
  onPick: (ids: string[], open: string) => void;
  besides: Besides;
  /** Choose the layout of a new slide. */
  onLayout: Command;
  actions: SlideActions;
}) {
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => {
    list.current?.querySelector('[aria-current="true"]')?.scrollIntoView({
      block: 'nearest',
      inline: 'nearest',
    });
  }, [current]);
  // The keys go along to the slide that is open, as after a paste, or after the one that had them is
  // deleted. A slide that goes takes the focus with it and says nothing, so it is asked before that.
  const more = useRef<HTMLDivElement>(null);
  const held = useRef(false);
  if (list.current?.contains(document.activeElement)) held.current = true;
  const opened = useRef(current);
  useEffect(() => {
    const moved = opened.current !== current;
    opened.current = current;
    const now = document.activeElement;
    const inside = !!list.current?.contains(now);
    // Something else took them, such as the words of a new slide.
    if (!inside && now && now !== document.body) held.current = false;
    if (!held.current || (inside && !moved)) return;
    const to =
      list.current?.querySelector<HTMLElement>('[aria-current="true"]') ??
      (strip.length === 0 ? more.current?.querySelector('button') : undefined);
    to?.focus();
  });
  const lines = useLines(
    model,
    sources,
    strip.map((p) => p.slide),
  );
  const deck = strip.filter((p) => p.n !== null).map((p) => p.slide.id);

  /** What an action on a slide is about: every picked one when it is among them. */
  const along = (id: string) => (picked.includes(id) ? picked : [id]);
  const drag = useSlideDrag(deck, actions.move, along);
  /** Where a range of slides starts. */
  const anchor = useRef<string | undefined>(undefined);
  const upTo = (id: string) => {
    const start = anchor.current;
    const from = deck.indexOf(start && picked.includes(start) ? start : (current ?? id));
    const to = deck.indexOf(id);
    if (from < 0 || to < 0) return onOpen(id);
    anchor.current = deck[from];
    onPick(deck.slice(Math.min(from, to), Math.max(from, to) + 1), id);
  };
  const press = (e: MouseEvent, id: string) => {
    const isSlide = deck.includes(id);
    if (e.shiftKey && isSlide) return upTo(id);
    anchor.current = id;
    if (!(e.ctrlKey || e.metaKey) || !isSlide) return onPick([id], id);
    const rest = picked.filter((p) => p !== id);
    // The last one stays picked, and the open slide is always one of them.
    if (!picked.includes(id)) onPick([...picked, id], id);
    else if (rest.length > 0) onPick(rest, id === current ? rest.at(-1)! : current!);
  };

  // Tab stops once in the strip, at the slide that is open; the arrows go through the others.
  const ids = strip.map((p) => p.slide.id);
  const stop = current && ids.includes(current) ? current : ids[0];
  const go = (e: KeyboardEvent, id: string) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === 'Escape' && picked.length > 1 && current) {
      e.preventDefault();
      return onPick([current], current);
    }
    if ((e.key === 'Delete' || e.key === 'Backspace') && editable && deck.includes(id)) {
      e.preventDefault();
      return actions.remove(along(id));
    }
    // With Shift the arrows pick as they go, over what is only suggested.
    const ids = e.shiftKey ? deck : strip.map((p) => p.slide.id);
    const at = ids.indexOf(id);
    if (at < 0) return;
    const to = {
      ArrowUp: at - 1,
      ArrowLeft: at - 1,
      ArrowDown: at + 1,
      ArrowRight: at + 1,
      Home: 0,
      End: ids.length - 1,
    }[e.key];
    const next = to === undefined ? undefined : ids[to];
    if (next === undefined) return;
    e.preventDefault();
    if (e.shiftKey) upTo(next);
    else {
      anchor.current = next;
      onPick([next], next);
    }
    const place = strip.findIndex((p) => p.slide.id === next);
    list.current?.querySelectorAll<HTMLElement>('.dk-thumb')[place]?.focus();
  };

  const now = useRef<Now>(null!);
  now.current = {
    along,
    deck,
    skipped,
    editable,
    actions,
    current,
    besides,
    onPick,
    press,
    go,
    drag,
    back: () => list.current?.querySelector<HTMLElement>('[aria-current="true"]')?.focus(),
  };

  return (
    <div className="dk-filmstrip">
      <ol
        ref={list}
        {...drag.list}
        onBlur={(e) => {
          // The person went elsewhere, which is no reason to come back.
          if (e.target.isConnected && document.hasFocus())
            held.current = !!list.current?.contains(e.relatedTarget);
        }}
      >
        {strip.map(({ slide, n }, i) => {
          const { id } = slide;
          const many = picked.length > 1 && picked.includes(id);
          return (
            <Row
              key={id}
              now={now}
              model={model}
              sources={sources}
              slide={slide}
              n={n}
              title={lines[i]!.replace(/\s+/g, ' ').trim()}
              skip={skipped.includes(id)}
              flag={flagged.has(id)}
              comments={commented.get(id) ?? 0}
              claude={id === claude}
              open={id === current}
              picked={many}
              together={many ? picked.length : 1}
              stop={id === stop}
              editable={editable}
              mark={drag.mark(id)}
            />
          );
        })}
      </ol>
      <div ref={more} className="dk-new-slide">
        <Button
          size="sm"
          disabled={!editable}
          onClick={() =>
            actions.add(current && deck.includes(current) ? current : (deck.at(-1) ?? null))
          }
        >
          <Plus size={14} aria-hidden="true" /> <span className="dk-roomy">New slide</span>
        </Button>
        <IconButton
          size="sm"
          label={onLayout.title}
          shortcut={onLayout.keys}
          disabled={!onLayout.enabled}
          onClick={onLayout.run}
        >
          <LayoutTemplate size={16} aria-hidden="true" />
        </IconButton>
      </div>
    </div>
  );
}

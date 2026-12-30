import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';
import { Button } from '@canvas/design';
import type { Slide } from './deck';
import type { Model } from './model';
import type { Sources } from './sources';
import { openPresenter, ownLink } from './link';
import { talkKeys, type Place } from './talk';
import { Drawn, hidden, Pointer, useLines } from './talkSlides';
import { useTalk } from './useTalk';

/** How long the pointer rests before it and the controls go. */
const REST_MS = 2500;
/** How long they stay when there is something to read. */
const READ_MS = 10_000;

const BLOCKED =
  'The browser blocked the presenter view. Allow pop-ups for this page, then press S.';
const PLACED = 'Move this window to the audience’s screen, then press F to fill it.';

/** A slide's transition into view, of the kinds the player knows and no longer than two seconds. */
function transitionOf(slide: Slide): { kind: string; ms: number } {
  const t = slide.transition as { kind?: unknown; ms?: unknown } | undefined;
  if (t?.kind !== 'fade' && t?.kind !== 'push') return { kind: 'none', ms: 0 };
  const ms = typeof t.ms === 'number' ? t.ms : 300;
  return { kind: t.kind, ms: Math.min(Math.max(ms, 50), 2000) };
}

/** Presenting: the slides over the whole window, and over the whole screen where the browser allows it. */
export function Player({
  model,
  sources,
  slides,
  start,
  presenter: opening,
  onSlide,
  onEnd,
}: {
  model: Model;
  sources: Sources;
  /** The slides to present, live: a change to one shows during the talk. */
  slides: Slide[];
  start: Place;
  /** The window of the presenter view when the talk starts with one; null when it was blocked. */
  presenter?: Window | null;
  /** Called with each slide as it opens. */
  onSlide: (slide: string) => void;
  onEnd: () => void;
}) {
  const link = ownLink();
  const talk = useTalk(slides, link, {
    place: start,
    blank: null,
    timer: { held: 0, since: Date.now() },
  });
  const { blank } = talk;
  const now = talk.now ?? start;
  // The slide being left stays under the new one while its transition plays.
  const [move, setMove] = useState<{
    on: string;
    from: string | null;
    /** The step the slide being left was on, which it keeps while it goes. */
    step: number;
    way: 'on' | 'back';
  }>({
    on: now.slide,
    from: null,
    step: 0,
    way: 'on',
  });
  const step = useRef(now.step);
  if (move.on !== now.slide) {
    const from = slides.findIndex((s) => s.id === move.on);
    setMove({
      on: now.slide,
      from: move.on,
      step: step.current,
      way: from > now.at ? 'back' : 'on',
    });
  }

  useEffect(() => {
    step.current = now.step;
  });

  const opened = useRef(onSlide);
  opened.current = onSlide;
  const onEnded = useRef(onEnd);
  onEnded.current = onEnd;
  useEffect(() => {
    if (now.slide) opened.current(now.slide);
  }, [now.slide]);

  const [pointing, setPointing] = useState(false);
  const presenter = useRef(opening);
  const presenting = () => !!presenter.current && !presenter.current.closed;
  const [note, setNote] = useState(
    opening === undefined ? null : opening === null ? BLOCKED : PLACED,
  );
  const openView = () => {
    presenter.current = openPresenter();
    setNote(!presenter.current ? BLOCKED : document.fullscreenElement ? null : PLACED);
  };
  const leaving = useRef(false);
  const over = useRef(false);
  const fullScreen = () => {
    if (document.fullscreenElement) {
      leaving.current = true;
      void document.exitFullscreen();
    } else {
      // Where the browser does not allow it, the slides fill the window.
      document.documentElement.requestFullscreen?.().then(
        // The talk can end before the browser has answered.
        () => over.current && void document.exitFullscreen(),
        () => {},
      );
    }
  };
  const end = () => {
    link.send({ type: 'end' });
    onEnd();
  };
  const actions = {
    forward: talk.forward,
    back: talk.back,
    open: talk.open,
    blank: talk.setBlank,
    fullScreen,
    end,
    presenter: openView,
    pointer: () => setPointing(!pointing),
    share: talk.share,
  };
  const latest = useRef(actions);
  latest.current = actions;

  const show = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const [awake, setAwake] = useState(false);
  useLayoutEffect(() => {
    const before = document.activeElement;
    const page = document.getElementById('root')!;
    page.inert = true;
    show.current!.focus();
    return () => {
      page.inert = false;
      if (before instanceof HTMLElement) before.focus();
    };
  }, []);
  useEffect(() => {
    // The page under the slides hears none of this: no key of the talk may change the deck.
    const onKey = talkKeys(() => latest.current);
    const key = (e: KeyboardEvent) => {
      onKey(e);
      e.stopPropagation();
    };
    const hold = (e: Event) => e.stopPropagation();
    const clipboard = ['copy', 'cut', 'paste'];
    // Leaving full screen, with Escape or the browser's own button, ends the talk, unless it goes
    // on in the presenter view.
    const screen = () => {
      if (document.fullscreenElement) setNote((n) => (n === PLACED ? null : n));
      else if (presenting()) setNote(PLACED);
      else if (!leaving.current) latest.current.end();
      leaving.current = false;
    };
    addEventListener('keydown', key, true);
    for (const name of clipboard) addEventListener(name, hold, true);
    document.addEventListener('fullscreenchange', screen);
    over.current = false;
    // With a presenter view, this window goes to the other screen first.
    if (!presenting()) latest.current.fullScreen();
    return () => {
      over.current = true;
      removeEventListener('keydown', key, true);
      for (const name of clipboard) removeEventListener(name, hold, true);
      document.removeEventListener('fullscreenchange', screen);
      if (document.fullscreenElement) void document.exitFullscreen();
    };
  }, []);
  useEffect(() => {
    const stop = link.listen((m) => {
      if (m.type === 'hello') latest.current.share();
      if (m.type === 'end') onEnded.current();
    });
    latest.current.share();
    const gone = () => link.send({ type: 'gone' });
    addEventListener('pagehide', gone);
    return () => {
      stop();
      removeEventListener('pagehide', gone);
    };
  }, [link]);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const stay = (ms: number) => {
      setAwake(true);
      clearTimeout(timer);
      timer = setTimeout(() => setAwake(false), ms);
    };
    const wake = () => stay(note ? READ_MS : REST_MS);
    // The controls that are there go in their time, with the note or after it.
    if (note || awake) wake();
    addEventListener('pointermove', wake);
    return () => {
      clearTimeout(timer);
      removeEventListener('pointermove', wake);
    };
  }, [note]);
  const none = slides.length === 0;
  useEffect(() => {
    if (none) latest.current.end();
  }, [none]);

  const names = useLines(model, sources, slides).map((title, i) => {
    return `Slide ${i + 1} of ${slides.length}${title ? `: ${title}` : ''}`;
  });
  const control = (label: string, run: () => void, off = false): ReactNode => (
    <Button size="sm" variant="ghost" disabled={off} onClick={run}>
      {label}
    </Button>
  );
  return createPortal(
    <div
      ref={show}
      className="dk-show"
      role="dialog"
      aria-modal="true"
      aria-label="Presenting"
      tabIndex={-1}
      data-awake={awake || undefined}
      data-pointing={pointing || undefined}
      onClick={(e) => {
        if ((e.target as Element).closest('.dk-show-controls')) return;
        if (e.clientX < innerWidth / 3) actions.back();
        else actions.forward();
      }}
    >
      <style>
        {slides
          .map((s, i) => {
            const step = i === now.at ? now.step : s.id === move.from ? move.step : undefined;
            return hidden('.dk-show', s, step ?? (i < now.at ? Infinity : 0));
          })
          .join('')}
      </style>
      <div
        ref={frame}
        className="dk-show-slides"
        data-way={move.way}
        // Once played, a transition does not play again when the deck changes around the slide.
        onAnimationEnd={() => setMove((m) => ({ ...m, from: null }))}
      >
        {slides.map((slide, i) => {
          const on = i === now.at;
          const left = slide.id === move.from;
          const { kind, ms } = transitionOf(slides[now.at]!);
          const moved = move.from !== null && (on || left);
          return (
            <div
              key={slide.id}
              className="dk-show-slide"
              data-state={on ? 'on' : left ? 'left' : undefined}
              data-transition={moved ? kind : undefined}
              aria-hidden={!on || undefined}
              style={{ '--dk-ms': `${ms}ms` } as CSSProperties}
            >
              <Drawn model={model} sources={sources} slide={slide} width={1280} label={names[i]!} />
            </div>
          );
        })}
        <Pointer link={link} on={pointing} frame={frame} />
      </div>
      {blank && <div className="dk-show-blank" data-color={blank} />}
      <div
        className="dk-show-controls"
        role="toolbar"
        aria-label="Presenting"
        // A press leaves the keys with the slides, so Space still goes on.
        onMouseDown={(e) => e.preventDefault()}
      >
        {control('Previous', actions.back, talk.atStart)}
        <span className="dk-show-count">{`${now.at + 1} of ${slides.length}`}</span>
        {control('Next', actions.forward, talk.atEnd)}
        {control('Full screen', fullScreen)}
        {control('Presenter view', openView)}
        {control('End', end)}
        {note && <p role="status">{note}</p>}
      </div>
      <p className="dc-sr-only" role="status" aria-label="Slide on screen">
        {blank ? 'The screen is blank.' : names[now.at]}
      </p>
    </div>,
    document.body,
  );
}

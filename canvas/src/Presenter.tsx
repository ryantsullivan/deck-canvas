import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { Button, Tooltip } from '@canvas/design';
import { clock, elapsed, Link } from './link';
import { paragraphs } from './markup';
import type { Model } from './model';
import { usePack } from './pack';
import { useSaid } from './useSaid';
import type { DeckSession } from './session';
import type { Sources } from './sources';
import { onScreen, stepsOf, talkKeys } from './talk';
import { Drawn, hidden, Pointer, useLines } from './talkSlides';
import { useTalk } from './useTalk';

const SIZES = [16, 20, 24, 30, 36];
const SIZE_KEY = 'deck-notes-size';

/** Speaker notes to read from: paragraphs, bullets and semibold words. */
function Script({ notes }: { notes: string }) {
  if (!notes.trim()) return <p className="dk-presenter-none">No notes for this slide.</p>;
  return paragraphs(notes).map(({ bullet, runs }, i) => (
    <p key={i} data-bullet={bullet || undefined} style={{ marginInlineStart: `${bullet}em` }}>
      {runs.map((r, k) => (r.bold ? <strong key={k}>{r.text}</strong> : r.text))}
    </p>
  ));
}

/**
 * The presenter view, in a window of its own: the slide on screen, the next one, the notes and a
 * timer. It moves the talk and follows it.
 */
export function Presenter({
  id,
  session,
  sources,
}: {
  /** The talk's id, from the window with the slides. */
  id: string;
  session: DeckSession;
  sources: Sources;
}) {
  const state = useSyncExternalStore(session.subscribe, session.getState);
  const [link, setLink] = useState<Link | null>(null);
  useEffect(() => {
    const link = new Link(id);
    setLink(link);
    return () => link.close();
  }, [id]);
  const { deck } = state.view;
  const { model, failed: problem } = usePack(deck ? (deck.pack?.name ?? 'neutral') : undefined);
  const title = deck?.title;
  useEffect(() => {
    document.title = title ? `Presenter view: ${title}` : 'Presenter view';
  }, [title]);
  if (problem) return <p className="dk-empty">{problem}</p>;
  if (!model || !link || !deck) return <p className="dk-empty">Opening the presenter view.</p>;
  return <PresenterView link={link} model={model} session={session} sources={sources} />;
}

function PresenterView({
  link,
  model,
  session,
  sources,
}: {
  link: Link;
  model: Model;
  session: DeckSession;
  sources: Sources;
}) {
  const { view, notes } = useSyncExternalStore(session.subscribe, session.getState);
  const slides = useMemo(
    () => onScreen(view.slides, view.deck?.skipped ?? [], model),
    [view, model],
  );
  const talk = useTalk(slides, link, null);
  const { now, timer } = talk;
  const [gone, setGone] = useState(false);
  useEffect(() => {
    const stop = link.listen((m) => {
      if (m.type === 'end') close();
      if (m.type === 'gone') setGone(true);
    });
    link.send({ type: 'hello' });
    return stop;
  }, [link]);

  const [time, setTime] = useState(Date.now);
  useEffect(() => {
    setTime(Date.now());
    const ticks = setInterval(() => setTime(Date.now()), 250);
    return () => clearInterval(ticks);
  }, [timer.since]);
  const running = timer.since !== null;
  const pause = () => {
    const at = Date.now();
    talk.setTimer(
      timer.since === null
        ? { ...timer, since: at }
        : { held: timer.held + at - timer.since, since: null },
    );
  };
  const restart = () => talk.setTimer({ held: 0, since: running ? Date.now() : null });

  const end = () => {
    link.send({ type: 'end' });
    close();
  };

  const [pointing, setPointing] = useState(false);
  const actions = {
    forward: talk.forward,
    back: talk.back,
    open: talk.open,
    blank: talk.setBlank,
    pointer: () => setPointing(!pointing),
    restart,
    end,
  };
  const latest = useRef(actions);
  latest.current = actions;
  useEffect(() => {
    const onKey = talkKeys(() => latest.current);
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, []);

  const [size, setSize] = useState(() => {
    const kept = SIZES.indexOf(Number(localStorage.getItem(SIZE_KEY)));
    return kept < 0 ? 1 : kept;
  });
  const resize = (by: 1 | -1) => {
    const next = Math.min(Math.max(size + by, 0), SIZES.length - 1);
    setSize(next);
    localStorage.setItem(SIZE_KEY, String(SIZES[next]));
  };
  // The notes of each slide are read from their start.
  const script = useRef<HTMLElement>(null);
  useEffect(() => {
    script.current?.scrollTo(0, 0);
  }, [now?.slide]);
  const frame = useRef<HTMLDivElement>(null);
  const shown = now ? slides[now.at] : undefined;
  const [said = ''] = useSaid(model, sources, [(shown && notes.get(shown.id)) ?? '']);
  const lines = useLines(model, sources, slides);
  const lineOf = (slide: (typeof slides)[number]) => lines[slides.indexOf(slide)] ?? '';

  if (!now)
    return (
      <p className="dk-empty">
        {gone
          ? 'The window with the slides was closed.'
          : 'Waiting for the window with the slides.'}
      </p>
    );
  const slide = slides[now.at]!;
  const next = slides[now.at + 1];
  const steps = stepsOf(slide).length;
  const count = `Slide ${now.at + 1} of ${slides.length}`;
  return (
    <main
      className="dk-presenter"
      aria-label="Presenter view"
      // A press on a button leaves the keys with the talk, so Space still goes on.
      onMouseDown={(e) => {
        if ((e.target as Element).closest('button')) e.preventDefault();
      }}
    >
      <style>{hidden('.dk-presenter-now', slide, now.step)}</style>
      <header>
        <span className="dk-presenter-clock" role="timer" aria-label="Time talking">
          {clock(elapsed(timer, time))}
        </span>
        <Button size="sm" variant="ghost" onClick={pause}>
          {running ? 'Pause' : 'Resume'}
        </Button>
        <Tooltip content="Restart timer" shortcut="R">
          <Button size="sm" variant="ghost" onClick={restart}>
            Restart timer
          </Button>
        </Tooltip>
        <span className="dk-presenter-time" aria-label="Time now">
          {new Date(time).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}
        </span>
        <Button size="sm" onClick={end}>
          End
        </Button>
      </header>
      {gone && (
        <p className="dk-presenter-gone" role="alert">
          The window with the slides was closed. Present again from the deck for a new presenter
          view.
        </p>
      )}
      <section className="dk-presenter-now" aria-label="On screen">
        <h2>
          {count}
          {steps > 0 && <span>{`, step ${now.step} of ${steps}`}</span>}
        </h2>
        <div ref={frame} className="dk-presenter-slide" data-pointing={pointing || undefined}>
          <Drawn
            model={model}
            sources={sources}
            slide={slide}
            width={1280}
            label={`${count}: ${lineOf(slide)}`}
          />
          <Pointer link={link} on={pointing} frame={frame} />
          {talk.blank && <p className="dk-presenter-blank">{`The screen is ${talk.blank}.`}</p>}
        </div>
        <div className="dk-presenter-controls" role="toolbar" aria-label="Move the talk">
          <Tooltip content="Previous" shortcut="ArrowLeft">
            <Button size="sm" disabled={talk.atStart} onClick={talk.back}>
              Previous
            </Button>
          </Tooltip>
          <Tooltip content="Next" shortcut="ArrowRight">
            <Button size="sm" variant="primary" disabled={talk.atEnd} onClick={talk.forward}>
              Next
            </Button>
          </Tooltip>
          <select
            className="dc-field"
            aria-label="Go to slide"
            value={now.at}
            onChange={(e) => {
              talk.open(Number(e.target.value));
              // The keys go back to moving the talk.
              e.target.blur();
            }}
          >
            {slides.map((s, i) => (
              <option key={s.id} value={i}>
                {`${i + 1}. ${lines[i] || 'No title'}`}
              </option>
            ))}
          </select>
          <Tooltip content="Blank screen" shortcut="B">
            <Button
              size="sm"
              variant="ghost"
              aria-pressed={talk.blank !== null}
              onClick={() => talk.setBlank(talk.blank ?? 'black')}
            >
              Blank screen
            </Button>
          </Tooltip>
          <Tooltip content="Pointer" shortcut="L">
            <Button
              size="sm"
              variant="ghost"
              aria-pressed={pointing}
              onClick={() => setPointing(!pointing)}
            >
              Pointer
            </Button>
          </Tooltip>
        </div>
      </section>
      <section className="dk-presenter-next" aria-label="Next slide">
        <h2>Next</h2>
        {next ? (
          <Drawn
            model={model}
            sources={sources}
            slide={next}
            width={640}
            label={`Next: ${lineOf(next)}`}
          />
        ) : (
          <p className="dk-presenter-none">This is the last slide.</p>
        )}
      </section>
      <section
        ref={script}
        className="dk-presenter-notes"
        aria-label="Speaker notes"
        // Long notes scroll, from the keyboard too.
        tabIndex={0}
        style={{ fontSize: SIZES[size] }}
      >
        <Script notes={said} />
      </section>
      <footer>
        <Button size="sm" variant="ghost" disabled={size === 0} onClick={() => resize(-1)}>
          <span aria-hidden="true">A−</span>
          <span className="dc-sr-only">Smaller notes</span>
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={size === SIZES.length - 1}
          onClick={() => resize(1)}
        >
          <span aria-hidden="true">A+</span>
          <span className="dc-sr-only">Larger notes</span>
        </Button>
      </footer>
    </main>
  );
}

import { useEffect, useRef, useState } from 'react';
import type { Slide } from './deck';
import type { Link, Talk, Timer } from './link';
import { back, forward, openAt, settled, stepsOf, type Blank, type Place } from './talk';

export interface Talking {
  /** Where the talk is in the deck as it is now; null until the slides window has said. */
  now: Place | null;
  blank: Blank;
  timer: Timer;
  /** Nothing comes before, or after. */
  atStart: boolean;
  atEnd: boolean;
  forward: () => void;
  back: () => void;
  open: (at: number) => void;
  setBlank: (color: Blank) => void;
  setTimer: (timer: Timer) => void;
  /** Send the talk as it is, to a window that asks. */
  share: () => void;
}

/** One talk, moved from this window or the other. Each window draws it from its own live deck. */
export function useTalk(slides: Slide[], link: Link, start: Talk | null): Talking {
  const [talk, setTalk] = useState(start);
  useEffect(() => link.listen((m) => m.type === 'talk' && setTalk(m.talk)), [link]);
  const now = talk && settled(slides, talk.place);
  // Kept as the deck changes, so that a slide that goes is followed by the one that took its place.
  // One this window has not had yet, with the other window ahead of it, is waited for instead.
  const had = useRef<string | null>(null);
  const place = talk?.place.slide;
  if (now?.slide && now.slide === place) had.current = place;
  const here = !!now?.slide && had.current === place;
  if (here) {
    const { slide, at, step } = talk!.place;
    if (now.slide !== slide || now.at !== at || now.step !== step)
      setTalk({ ...talk!, place: now });
  }
  const latest = useRef(talk);
  latest.current = here ? { ...talk!, place: now } : talk;
  const change = (patch: Partial<Talk>) => {
    if (!latest.current) return;
    latest.current = { ...latest.current, ...patch };
    setTalk(latest.current);
    link.send({ type: 'talk', talk: latest.current });
  };
  const go = (next: (slides: Slide[], place: Place) => Place) => {
    if (!latest.current || slides.length === 0) return;
    // The first move after a blank screen brings the slide back.
    change(latest.current.blank ? { blank: null } : { place: next(slides, latest.current.place) });
  };
  const slide = now && slides[now.at];
  return {
    now: slide ? now : null,
    blank: talk?.blank ?? null,
    timer: talk?.timer ?? { held: 0, since: null },
    atStart: !now || (now.at <= 0 && now.step === 0),
    atEnd: !slide || (now.at === slides.length - 1 && now.step === stepsOf(slide).length),
    forward: () => go(forward),
    back: () => go(back),
    open: (at) => {
      if (slides.length > 0) change({ blank: null, place: openAt(slides, at) });
    },
    setBlank: (color) => change({ blank: latest.current?.blank === color ? null : color }),
    setTimer: (timer) => change({ timer }),
    share: () => {
      if (latest.current) link.send({ type: 'talk', talk: latest.current });
    },
  };
}

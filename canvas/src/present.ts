import type { Command } from './commands';
import type { Slide } from './deck';
import { openPresenter } from './link';
import { openAt, presented, startAt, type Place } from './talk';

/** The commands that start a talk, from the open slide or the first one. */
export function presentCommands(
  slides: Slide[],
  skipped: string[],
  open: string | undefined,
  ready: boolean,
  start: (talk: { place: Place; presenter?: Window | null }) => void,
): Command[] {
  const showing = presented(slides, skipped);
  const command = (id: string, title: string, keys: string, run: () => void): Command => ({
    id,
    title,
    group: 'Present',
    keys,
    keywords: ['play', 'full screen', 'slideshow', 'talk', 'notes', 'timer'],
    enabled: ready && showing.length > 0,
    run,
  });
  return [
    command('present', 'Present from this slide', 'Mod-Enter', () =>
      start({ place: startAt(slides, skipped, open) }),
    ),
    command('present.start', 'Present from the start', 'Mod-Shift-Enter', () =>
      start({ place: openAt(showing, 0) }),
    ),
    command('present.view', 'Present with presenter view', 'Alt-Shift-S', () =>
      start({ place: startAt(slides, skipped, open), presenter: openPresenter() }),
    ),
  ];
}

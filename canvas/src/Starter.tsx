import type { ReactNode } from 'react';
import { Button, IconButton, THE_AI } from '@canvas/design';
import { X } from '@canvas/design/icons';
import type { Command } from './commands';
import { iconOf } from './icons';

/** Once closed, it stays closed for that deck, where the browser lets a page remember. */
const key = (path: string) => `deck-started:${path}`;
export function wasClosed(path: string): boolean {
  try {
    return localStorage.getItem(key(path)) !== null;
  } catch {
    return false;
  }
}
export function rememberClosed(path: string) {
  try {
    localStorage.setItem(key(path), '');
  } catch {
    // It is closed for now, and shows again on the next visit.
  }
}

const steps = (commands: Command[]): ReactNode =>
  commands.map((c) => (
    <Button key={c.id} size="sm" disabled={!c.enabled} onClick={c.run}>
      {iconOf(c.id)}
      {c.title}
    </Button>
  ));

/** Under a deck that has only its cover: the ways to go on. */
export function Starter({ commands, onClose }: { commands: Command[]; onClose: () => void }) {
  return (
    <section className="dk-starter" aria-label="Where to begin">
      <p>What comes next?</p>
      <div>{steps(commands)}</div>
      <IconButton label="Close" size="sm" onClick={onClose}>
        <X size={16} aria-hidden="true" />
      </IconButton>
    </section>
  );
}

/** Under a slide with nothing on it: the ways to put something there. */
export function EmptySlide({ commands }: { commands: Command[] }) {
  return (
    <section className="dk-empty-slide" aria-label="Nothing on this slide">
      <p>Nothing is on this slide.</p>
      <div>{steps(commands.filter((c) => c.enabled))}</div>
    </section>
  );
}

/** In place of a slide, while the deck has none. */
export function NoSlides({ commands }: { commands: Command[] }) {
  return (
    <section className="dk-no-slides" aria-label="Where to begin">
      <h2>This deck has no slides</h2>
      <p>Add one here, or ask {THE_AI} in your chat for a first draft.</p>
      <div>{steps(commands)}</div>
    </section>
  );
}

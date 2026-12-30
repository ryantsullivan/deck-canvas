// The windows of one talk, the slides and the presenter view, kept in step over a BroadcastChannel.
// The slides window holds the talk; the presenter view asks for it when it opens, or opens again.
import type { Blank, Place } from './talk';

/** The time spent talking: what had passed by `since`, and when it last started, if it is running. */
export interface Timer {
  held: number;
  since: number | null;
}

export interface Talk {
  place: Place;
  blank: Blank;
  timer: Timer;
}

/** A place on the slide, as a share of its width and height. */
export interface Spot {
  x: number;
  y: number;
}

export type Message =
  /** Where the talk is now, from whichever window moved it. */
  | { type: 'talk'; talk: Talk }
  /** The presenter view opened and asks where the talk is. */
  | { type: 'hello' }
  | { type: 'pointer'; at: Spot | null }
  /** The talk is over. */
  | { type: 'end' }
  /** The slides window closed or loaded again, with the talk not ended. */
  | { type: 'gone' };

export class Link {
  private readonly channel: BroadcastChannel;
  private listeners = new Set<(message: Message) => void>();

  constructor(id: string) {
    this.channel = new BroadcastChannel(`deck-talk-${id}`);
    this.channel.onmessage = (e: MessageEvent<Message>) => {
      for (const listener of this.listeners) listener(e.data);
    };
  }

  send(message: Message) {
    this.channel.postMessage(message);
  }

  listen(listener: (message: Message) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  close() {
    this.channel.close();
  }
}

/** This page's id for its talks: two tabs never share one, whatever deck each has open. */
const id = Array.from(crypto.getRandomValues(new Uint32Array(3)), (n) => n.toString(36)).join('');

let own: Link | undefined;

/** The link of the talks this page gives. */
export function ownLink(): Link {
  own ??= new Link(id);
  return own;
}

/** Open the presenter view of this page's talk, or show the one that is open; null when blocked. */
export function openPresenter(): Window | null {
  const url = new URL(location.href);
  url.searchParams.set('presenter', id);
  return window.open(url, `deck-presenter-${id}`, 'popup,width=1280,height=800');
}

/** The time a timer shows, in whole seconds. */
export function elapsed(timer: Timer, now: number): number {
  const running = timer.since === null ? 0 : Math.max(0, now - timer.since);
  return Math.floor((timer.held + running) / 1000);
}

export function clock(seconds: number): string {
  const two = (n: number) => String(n).padStart(2, '0');
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

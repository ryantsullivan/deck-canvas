// Exporting from the canvas: the engine writes the file to the project's `build` folder, as it does
// when Claude asks, and answers with it for the browser to download. A card says what to look at before it is shared.
import { useEffect, useRef, useState } from 'react';
import * as Y from 'yjs';
import {
  readExport,
  ExportCard as SharedCard,
  useExport as useSharedExport,
  type ExportLook,
  type ExportPhase,
} from '@canvas/design';
import { inWords } from './aloud';
import type { Command } from './commands';
import type { Slide } from './deck';
import { PERSON } from './edit';

type Format = 'pptx' | 'pdf' | 'html' | 'png' | 'script';

interface Ask {
  format: Format;
  /** What the file is, in the words of the card. */
  what: string;
  fonts?: 'standard';
  slide?: string;
}

interface Done {
  file: string;
  warnings: { slide: string; message: string }[];
  notes: string[];
}

/** The deck as the page shows it, and how a text reads there with its facts filled in. */
export interface Shown {
  slides: Slide[];
  said: (text: string) => string;
}

/** A thing to look at, and the slide it is on. */
interface Look extends ExportLook {
  slide?: string;
}

/** What the engine says of an export, with the elements it names put in the words they show now. */
function toLookAt({ warnings, notes }: Done, { slides, said }: Shown): Look[] {
  return [
    ...warnings.map(({ slide, message }) => {
      const on = slides.find((s) => s.id === slide);
      return { words: inWords(message, on?.elements ?? [], said), slide };
    }),
    ...notes.map((note) => {
      const n = Number(/^Slide (\d+)/.exec(note)?.[1]);
      return { words: inWords(note, slides[n - 1]?.elements ?? [], said) };
    }),
  ];
}

/** What the page has of the deck, for the engine to wait until it has it too. */
const seen = (doc: Y.Doc) =>
  btoa(Array.from(Y.encodeSnapshot(Y.snapshot(doc)), (b) => String.fromCharCode(b)).join(''));

/**
 * Exports of a deck, one at a time. The engine exports its own copy, so it waits for the last edits
 * of the page, and nothing is exported while the page is out of step with it.
 */
export function useExport(deck: string, doc: Y.Doc, away: boolean, shown: Shown) {
  const { phase, start, close } = useSharedExport();
  const page = useRef({ doc, away, shown });
  page.current = { doc, away, shown };
  const make = async ({ format, fonts, slide }: Ask, signal: AbortSignal) => {
    const lost = new Error('The canvas did not answer. Try again when the deck is connected.');
    if (page.current.away) throw lost;
    const response = await fetch('/api/deck/export', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ path: deck, format, fonts, slide, seen: seen(page.current.doc) }),
      signal,
    }).catch(() => {
      throw lost;
    });
    if (!response.ok) throw new Error(await response.text());
    const [done, content] = await readExport<Done>(await response.blob()).catch(() => {
      throw lost;
    });
    return { file: done.file, content, looks: toLookAt(done, page.current.shown) };
  };
  return {
    phase,
    start: (ask: Ask) => start(ask.what, (signal) => make(ask, signal)),
    close,
  };
}

/** The commands that export the deck, and one slide of it. */
export function exportCommands(
  start: (ask: Ask) => void,
  ready: boolean,
  slide: string | undefined,
): Command[] {
  const command = (id: string, title: string, keys: string, ask: Ask, keywords: string[]) => ({
    id: `export.${id}`,
    title,
    group: 'Export' as const,
    keys,
    keywords: ['download', 'save', 'share', ...keywords],
    enabled: ready && (ask.format !== 'png' || !!slide),
    run: () => start(ask),
  });
  return [
    command(
      'pptx',
      'Export as PowerPoint',
      'Alt-Shift-1',
      { format: 'pptx', what: 'PowerPoint file' },
      ['pptx'],
    ),
    command(
      'standard',
      'Export as PowerPoint in standard fonts',
      'Alt-Shift-2',
      { format: 'pptx', fonts: 'standard', what: 'PowerPoint file in standard fonts' },
      ['pptx', 'arial'],
    ),
    command('pdf', 'Export as PDF', 'Alt-Shift-3', { format: 'pdf', what: 'PDF' }, ['print']),
    command('html', 'Export as a web page', 'Alt-Shift-4', { format: 'html', what: 'web page' }, [
      'html',
      'offline',
    ]),
    command(
      'png',
      'Export this slide as a picture',
      'Alt-Shift-5',
      { format: 'png', slide, what: 'picture' },
      ['png', 'image'],
    ),
    command(
      'script',
      'Export the talk track',
      'Alt-Shift-6',
      { format: 'script', what: 'talk track' },
      ['notes', 'script', 'rehearse'],
    ),
  ];
}

/**
 * What became of the last export. Once the person goes on with the deck the card makes room: it goes,
 * or stays as one line while there is something to look at. It stays while they are in it.
 */
export function ExportCard({
  doc,
  phase,
  slides,
  onSlide,
  onClose,
  onLost,
  covered,
}: {
  doc: Y.Doc;
  phase: ExportPhase | null;
  slides: Slide[];
  onSlide: (slide: string) => void;
  onClose: () => void;
  /** Give the keys to the slide. */
  onLost: () => void;
  /** The details are open over the slide, where the card has little room. */
  covered: boolean;
}) {
  const [folded, setFolded] = useState(false);
  // Only details that open over a card already there ask it to make room: a new one is seen first.
  const seen = useRef({ phase, covered });
  useEffect(() => {
    const opened = covered && seen.current.phase === phase && !seen.current.covered;
    seen.current = { phase, covered };
    setFolded(false);
    if (phase?.at !== 'done') return;
    const makeRoom = () => {
      if (document.querySelector('.dc-export:is(:hover, :focus-within)')) return;
      if (phase.made.looks.length > 0) setFolded(true);
      else onClose();
    };
    if (opened) makeRoom();
    const edited = (_: Uint8Array, origin: unknown) => {
      if (origin === PERSON) makeRoom();
    };
    doc.on('update', edited);
    return () => doc.off('update', edited);
  }, [phase, doc, onClose, covered]);
  // The way to a slide is by where it is now, as the person may move or delete it.
  const withWay = ({ words, slide }: Look): ExportLook => {
    const at = slides.findIndex((s) => s.id === slide);
    if (at < 0) return { words };
    return { words, go: { label: `Go to slide ${at + 1}`, run: () => onSlide(slides[at]!.id) } };
  };
  return (
    <SharedCard
      phase={
        phase?.at === 'done'
          ? { ...phase, made: { ...phase.made, looks: phase.made.looks.map(withWay) } }
          : phase
      }
      onClose={onClose}
      onLost={onLost}
      folded={folded}
      onUnfold={() => setFolded(false)}
    />
  );
}

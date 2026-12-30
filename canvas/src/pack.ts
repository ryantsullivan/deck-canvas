// The deck's brand pack: its look and layouts for the deck model, and its fonts for the page.
import { useEffect, useState } from 'react';
import { Model } from './model';

interface Face {
  family: string;
  weight: number;
  italic: boolean;
  href: string;
}

interface Answer {
  pack: { name: string; label: string; version: string };
  faces: Face[];
  /** Why the deck is not drawn with the pack it names, when it is not. */
  problem: string | null;
  /** What tells this answer from one after the pack's files changed. */
  stamp: string;
}

/** How often to ask whether the pack changed, while the page is visible. */
const RECHECK_MS = 3000;

/** The one deck model of the page, which keeps the fonts it was given. */
let loaded: Promise<Model> | null = null;

function deckModel(): Promise<Model> {
  loaded ??= Model.load().catch((e: unknown) => {
    loaded = null;
    throw e;
  });
  return loaded;
}

/** A face that loaded, with its file, which the deck model measures on. */
interface Loaded {
  face: Face;
  file: ArrayBuffer;
  font: FontFace;
}

/** The faces the page draws with, by address. */
const added = new Map<string, Loaded>();

/** Fetch a face, unless the page has it. */
async function load(face: Face): Promise<Loaded | null> {
  const known = added.get(face.href);
  if (known) return known;
  try {
    const response = await fetch(face.href);
    if (!response.ok) return null;
    const file = await response.arrayBuffer();
    const font = new FontFace(face.family, file, {
      weight: String(face.weight),
      style: face.italic ? 'italic' : 'normal',
    });
    await font.load();
    return { face, file, font };
  } catch {
    return null;
  }
}

const alike = (a: Face, b: Face) =>
  a.family.toLowerCase() === b.family.toLowerCase() &&
  a.weight === b.weight &&
  a.italic === b.italic;

/**
 * Give the page and the deck model, which measures text on them, a pack's fonts and no others, as
 * the engine has them. Where a face did not load, the one it replaces stays, or else its text is in
 * a fallback font. All at once, so no slide is drawn between one set and the other.
 */
function setFonts(faces: Face[], loaded: Loaded[], model: Model): void {
  const here = new Set(loaded.map((l) => l.face.href));
  const failed = faces.filter((f) => !here.has(f.href));
  for (const [href, { face, font }] of [...added]) {
    if (here.has(href) || failed.some((f) => alike(f, face))) continue;
    added.delete(href);
    model.forgetFont(face);
    document.fonts.delete(font);
  }
  for (const one of loaded) {
    if (!added.has(one.face.href)) document.fonts.add(one.font);
    added.set(one.face.href, one);
    // Again for those that stay: the model forgets a face by its look, which two files may share.
    model.addFont(one.file);
  }
}

export interface Packed {
  /** The deck model drawing with the deck's pack, once both are here. */
  model: Model | null;
  /** Why nothing can be drawn. */
  failed: string | null;
  /** Something the person should know about the pack. */
  problem: string | null;
  /** The name people see of the pack it is drawn with. */
  label: string | null;
}

const NONE: Packed = { model: null, failed: null, problem: null, label: null };

/** The deck model with the brand pack named `name`, which a deck that is not read yet does not have. */
export function usePack(name: string | undefined): Packed {
  const [state, setState] = useState<Packed>(NONE);
  // Counts the tries to read a pack, or fonts of it, that did not arrive.
  const [tries, setTries] = useState(0);
  // Counts the changes to its files.
  const [edits, setEdits] = useState(0);
  useEffect(() => {
    if (name === undefined) return;
    let live = true;
    let again: ReturnType<typeof setTimeout> | undefined;
    let watch: ReturnType<typeof setInterval> | undefined;
    (async () => {
      const [bare, answer] = await Promise.all([deckModel(), read(name)]);
      if (!live) return;
      const faces = answer?.faces ?? [];
      const loaded = (await Promise.all(faces.map(load))).filter((l) => l !== null);
      if (!live) return;
      if (answer) setFonts(faces, loaded, bare);
      const model = bare.withPack(answer?.pack ?? null);
      setState({
        model,
        failed: null,
        problem: answer ? answer.problem : UNREAD,
        label: answer?.problem === null ? answer.pack.label : null,
      });
      // Someone may be tuning the pack's files, or adding the pack the deck asks for.
      if (answer)
        watch = setInterval(() => {
          if (document.visibilityState !== 'visible') return;
          void changed(name, answer.stamp).then((yes) => {
            if (yes && live) setEdits((n) => n + 1);
          });
        }, RECHECK_MS);
      if (!answer || loaded.length < faces.length)
        again = setTimeout(() => setTries(tries + 1), Math.min(2 ** tries, 30) * 1000);
    })().catch((e: unknown) => {
      if (live) setState({ ...NONE, failed: String(e) });
    });
    return () => {
      live = false;
      clearTimeout(again);
      clearInterval(watch);
    };
  }, [name, tries, edits]);
  return state;
}

const UNREAD =
  'The brand pack could not be read, so the deck is drawn in the neutral look until it can be.';

/** Whether the engine has something else for a pack than what has this stamp. */
async function changed(name: string, stamp: string): Promise<boolean> {
  try {
    const response = await fetch(`/api/deck/pack?${new URLSearchParams({ name, stamp })}`);
    return response.ok && ((await response.json()) as Answer).stamp !== stamp;
  } catch {
    return false;
  }
}

/** Read a pack from the engine. Without an answer the deck is drawn in the built-in neutral pack. */
async function read(name: string): Promise<Answer | null> {
  try {
    const response = await fetch(`/api/deck/pack?${new URLSearchParams({ name })}`);
    return response.ok ? ((await response.json()) as Answer) : null;
  } catch {
    return null;
  }
}

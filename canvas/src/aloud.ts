// How the page names the things on a slide in words.
import type { Element } from './deck';
import { findElement } from './edit';
import { plain } from './markup';
import { KINDS } from './review';

/** An element in a few words: what it is, and what it says, with `said` filling in its facts. */
export function aloud(e: Element, said: (text: string) => string): string {
  const kind = e.zone === 'title' || e.tag === 'h1' ? 'title' : (KINDS[e.type] ?? e.type);
  const inside = Array.isArray(e.children) ? ` of ${e.children.length}` : '';
  const says = [e.text, e.alt].find((s): s is string => typeof s === 'string' && s.trim() !== '');
  const words = says && plain(said(says)).replace(/\s+/g, ' ').trim();
  return `${kind[0]!.toUpperCase()}${kind.slice(1)}${inside}${words ? `: ${words}` : ''}`;
}

/**
 * What the engine says of a slide, for the person: it names elements by their ids, which are for
 * Claude. Here each is named by what it says, or by what it is. The first name between backticks is
 * the element a message is about; the others are layouts, fonts and the like and stay, but for the
 * element that a line meets.
 */
export function inWords(
  message: string,
  elements: Element[],
  said: (text: string) => string,
): string {
  const waiting = /^`[^`]+` is a placeholder \((“.*”)\); fill it, or .*$/s.exec(message);
  if (waiting) return `The placeholder ${waiting[1]} still has to be filled in.`;
  const about = /`([^`]+)`/.exec(message)?.[1];
  const met = /` meets `([^`]+)`/.exec(message)?.[1];
  const words = message.replace(/(\w+ )?`([^`]+)`/g, (whole, before: string = '', id: string) => {
    const e = id === about || id === met ? findElement(elements, id) : undefined;
    if (!e) return whole;
    const says = [e.text, e.exhibit, e.alt].find(
      (s): s is string => typeof s === 'string' && s.trim() !== '',
    );
    const one = says && plain(said(says)).replace(/\s+/g, ' ').trim();
    if (one) return `${before}“${one.length > 40 ? `${one.slice(0, 39)}…` : one}”`;
    const kind = KINDS[e.type] ?? e.type;
    // "Chart `e-1` is…" has said what it is.
    const named = [kind, e.type, 'element'].includes(before.trim().toLowerCase());
    return named ? before.trimEnd() : `${before}the ${kind}`;
  });
  return words.charAt(0).toUpperCase() + words.slice(1);
}

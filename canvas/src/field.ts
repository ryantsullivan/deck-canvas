// Editing the paragraphs of the field that text is typed in on the slide: which line the caret is in,
// bullets, copying and pasting with their look, and an undo that knows all of it.
import { markupFrom, markupOf, paragraphsOf } from './rich';

/** What words copied in the field keep their look by, beside the plain text for other places. */
const MARKUP = 'application/x-deck-markup';

type Say = (cited: string) => string;

const caret = (node: Node, offset: number) => getSelection()?.collapse(node, offset);

const isLine = (node: Node | null): node is HTMLElement =>
  node instanceof HTMLElement && node.tagName === 'DIV';

/** The line the caret is in. */
export function lineAt(field: HTMLElement): HTMLElement | null {
  let node = getSelection()?.focusNode ?? null;
  while (node && node.parentNode !== field) node = node.parentNode;
  return isLine(node) ? node : null;
}

/** What comes before the caret in its line. */
export function before(line: HTMLElement): string {
  const s = getSelection();
  if (!s?.focusNode || !line.contains(s.focusNode)) return '';
  const range = document.createRange();
  range.selectNodeContents(line);
  range.setEnd(s.focusNode, s.focusOffset);
  return range.toString();
}

/** The lines the selection touches. */
export function linesPicked(field: HTMLElement): HTMLElement[] {
  const s = getSelection();
  return [...field.childNodes].filter(
    (c): c is HTMLElement => isLine(c) && !!s?.containsNode(c, true),
  );
}

export const levelOf = (line: HTMLElement | null) => Number(line?.dataset.level ?? 0);

/** Set how far in a bullet is; 0 makes it a plain line. */
export function setLevel(line: HTMLElement, level: number): void {
  if (level > 0) line.dataset.level = String(Math.min(level, 9));
  else delete line.dataset.level;
}

/** Tell the field that its words changed in a way the browser did not make. */
const told = (field: HTMLElement): void =>
  void field.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'formatChange' }));

/** The picked lines, without a last one the selection only reaches the start of. */
function wholeLines(field: HTMLElement): HTMLElement[] {
  const lines = linesPicked(field);
  const range = getSelection()!.getRangeAt(0);
  const last = lines.at(-1);
  if (lines.length < 2 || !last) return lines;
  const upTo = document.createRange();
  upTo.selectNodeContents(last);
  upTo.setEnd(range.endContainer, range.endOffset);
  return upTo.toString() ? lines : lines.slice(0, -1);
}

/** Make the picked lines a list, or plain lines when they all are one. */
export function toggleList(field: HTMLElement): void {
  const lines = wholeLines(field);
  const all = lines.every((line) => levelOf(line) > 0);
  for (const line of lines) if (all || levelOf(line) === 0) setLevel(line, all ? 0 : 1);
  told(field);
}

/** The words the selection holds, or a cited number, which is one thing. */
function pieces(field: HTMLElement, range: Range): ChildNode[] {
  const out: ChildNode[] = [];
  const walk = (node: ChildNode) => {
    if (!range.intersectsNode(node)) return;
    if (node instanceof HTMLElement && node.dataset.cites === undefined)
      return [...node.childNodes].forEach(walk);
    if (!node.textContent) return;
    // A range that ends where some words begin holds none of them.
    const own = document.createRange();
    own.selectNodeContents(node);
    if (
      range.compareBoundaryPoints(Range.START_TO_END, own) > 0 &&
      range.compareBoundaryPoints(Range.END_TO_START, own) < 0
    )
      out.push(node);
  };
  field.childNodes.forEach(walk);
  return out;
}

/** The words of a line, a cited number standing in for as many marks, and the place of each. */
function wordsIn(line: HTMLElement): { words: string; at: (offset: number) => [Node, number] } {
  const nodes: Text[] = [];
  const walk = (node: Node) =>
    node instanceof Text ? void nodes.push(node) : node.childNodes.forEach(walk);
  walk(line);
  const cited = (node: Text) => !!node.parentElement?.closest('[data-cites]');
  return {
    words: nodes.map((n) => (cited(n) ? ' '.repeat(n.length) : n.data)).join(''),
    at: (offset) => {
      let left = offset;
      for (const node of nodes) {
        if (left <= node.length && !cited(node)) return [node, left];
        left -= node.length;
      }
      return [line, line.childNodes.length];
    },
  };
}

const accentOf = (node: Node | null) =>
  (node instanceof Element ? node : node?.parentElement)?.closest<HTMLElement>('[data-accent]');

const accented = (...nodes: Node[]) => {
  const span = document.createElement('span');
  span.dataset.accent = '';
  span.append(...nodes);
  return span;
};

/** Give the picked words the accent colour, or take it away when they all have it. */
export function toggleAccent(field: HTMLElement): void {
  const s = getSelection();
  if (!s?.rangeCount || !field.contains(s.anchorNode) || !field.dataset.accents) return;
  const range = s.getRangeAt(0).cloneRange();
  // With only a caret it is the word that is in, if any, and the caret stays there.
  let caretAt: number | undefined;
  const line = lineAt(field);
  if (range.collapsed) {
    if (!line) return;
    const { words, at } = wordsIn(line);
    caretAt = before(line).length;
    const from = caretAt - /[\p{L}\p{N}\p{M}'\u2019-]*$/u.exec(words.slice(0, caretAt))![0].length;
    const to = caretAt + /^[\p{L}\p{N}\p{M}'\u2019-]*/u.exec(words.slice(caretAt))![0].length;
    if (from === to) return;
    range.setStart(...at(from));
    range.setEnd(...at(to));
  }
  // Only the picked part of the first and the last words.
  const { endContainer: last, endOffset } = range;
  if (last instanceof Text && endOffset < last.length) last.splitText(endOffset);
  const { startContainer: first, startOffset } = range;
  if (first instanceof Text && startOffset > 0) range.setStart(first.splitText(startOffset), 0);
  const picked = pieces(field, range);
  if (picked.length === 0) return;
  if (picked.every(accentOf)) {
    for (const accent of new Set(picked.map((node) => accentOf(node)!))) {
      // The words around the picked ones keep it.
      const kept: ChildNode[] = [];
      const walk = (node: ChildNode) => {
        if (picked.includes(node)) return;
        if (node instanceof HTMLElement && node.dataset.cites === undefined)
          return [...node.childNodes].forEach(walk);
        kept.push(node);
      };
      accent.childNodes.forEach(walk);
      for (const node of kept) node.replaceWith(accented(node.cloneNode(true)));
      accent.replaceWith(...accent.childNodes);
    }
  } else {
    for (const node of picked) {
      if (accentOf(node)) continue;
      const mark = document.createComment('');
      node.replaceWith(mark);
      mark.replaceWith(accented(node));
    }
  }
  if (caretAt !== undefined) {
    caret(...wordsIn(line!).at(caretAt));
    field.normalize();
    return told(field);
  }
  const after = document.createRange();
  after.setStartBefore(picked[0]!);
  after.setEndAfter(picked.at(-1)!);
  s.removeAllRanges();
  s.addRange(after);
  // Words cut in two on the way are one again.
  field.normalize();
  told(field);
}

/** How the picked words of a field look, for the buttons that change it. */
export interface PickedLook {
  bold: boolean;
  accent: boolean;
  list: boolean;
  /** All of it is bold as the layout has it, so there is none to give or take. */
  boldAlready: boolean;
  /** The accent colour can be seen there. */
  accents: boolean;
  /** Enter ends it, as in a title, so it has no list. */
  oneLine: boolean;
}

export function pickedLook(field: HTMLElement): PickedLook {
  const s = getSelection();
  const range = s?.rangeCount ? s.getRangeAt(0) : null;
  const lines = range ? wholeLines(field) : [];
  const words = range && !range.collapsed ? pieces(field, range) : [];
  return {
    bold: document.queryCommandState('bold'),
    accent: words.length > 0 ? words.every(accentOf) : !!accentOf(s?.focusNode ?? null),
    list: lines.length > 0 && lines.every((line) => levelOf(line) > 0),
    boldAlready: Number(getComputedStyle(field).fontWeight) >= 600,
    accents: !!field.dataset.accents,
    oneLine: field.ariaMultiLine === 'false',
  };
}

/** Give a line with nothing in it its height, and take that away from one with something. */
function hold(line: HTMLElement): void {
  const breaks = [...line.querySelectorAll('br')];
  if (!line.textContent) {
    if (breaks.length === 0) line.append(document.createElement('br'));
  } else if (breaks.length > 0 && line.lastChild === breaks.at(-1)) breaks.at(-1)!.remove();
}

/**
 * Put every word in a line of its own again: clearing the field takes its last line away, and what
 * is typed next would be loose in it.
 */
export function inLines(field: HTMLElement): void {
  const s = getSelection();
  const at = s && { node: s.focusNode, offset: s.focusOffset, one: s.isCollapsed };
  let line: HTMLElement | null = null;
  let moved = false;
  for (const node of [...field.childNodes]) {
    if (isLine(node)) {
      line = null;
      continue;
    }
    if (!line) {
      line = document.createElement('div');
      node.before(line);
    }
    line.append(node);
    moved = true;
  }
  if (!field.firstChild) {
    const only = document.createElement('div');
    only.append(document.createElement('br'));
    field.append(only);
    caret(only, 0);
  } else if (moved && at?.one && at.node) {
    if (at.node === field) caret(field.firstChild, 0);
    else caret(at.node, at.offset);
  }
  // A caret between two lines is after the words of the first of them.
  if (s?.isCollapsed && s.focusNode === field) {
    const before = field.childNodes[s.focusOffset - 1];
    const words = document.createRange();
    words.selectNodeContents(before ?? field.firstChild!);
    words.collapse(!before);
    caret(words.startContainer, words.startOffset);
  }
}

/** Put the caret in the line nearest to a point beside the words. */
export function caretNear(field: HTMLElement, x: number, y: number): void {
  const lines = [...field.childNodes].filter(isLine);
  const away = (r: DOMRect) => Math.max(r.top - y, y - r.bottom, 0);
  const boxes = lines.map((line) => line.getBoundingClientRect());
  const least = Math.min(...boxes.map(away));
  const at = boxes.findIndex((r) => away(r) === least);
  const line = lines[at];
  if (!line) return;
  const words = document.createRange();
  words.selectNodeContents(line);
  // Before the words only when the press is; anywhere else it is after them.
  words.collapse(x < words.getBoundingClientRect().left);
  field.focus({ preventScroll: true });
  getSelection()?.removeAllRanges();
  getSelection()?.addRange(words);
}

/** Copy the picked words with how they look. */
export function copyWords(clipboard: DataTransfer): boolean {
  const s = getSelection();
  if (!s || s.isCollapsed) return false;
  const range = s.getRangeAt(0);
  const some = document.createElement('div');
  some.append(range.cloneContents());
  // Within one line the copy has the words but not the bold around them.
  const inside = range.commonAncestorContainer;
  const around = (inside instanceof Element ? inside : inside.parentElement)!;
  some.toggleAttribute('data-kept', !!around.closest('[data-kept]'));
  for (const kind of ['b', '[data-accent]', '[data-tag]']) {
    const look = around.closest(kind);
    if (!look?.closest('.dk-typing')) continue;
    const copy = look.cloneNode() as HTMLElement;
    copy.append(...some.childNodes);
    some.append(copy);
  }
  clipboard.setData(MARKUP, markupOf(some));
  clipboard.setData('text/plain', s.toString());
  return true;
}

/** Put copied words where the caret is, with their look, and as bullets where they are a list. */
export function pasteWords(field: HTMLElement, clipboard: DataTransfer, say: Say): void {
  const text =
    clipboard.getData(MARKUP) ||
    markupFrom(clipboard.getData('text/html')) ||
    clipboard.getData('text/plain').replace(/[\r\n]+$/, '');
  if (!text) return;
  if (!getSelection()!.isCollapsed) document.execCommand('delete');
  // After the delete, which can take the last line away.
  inLines(field);
  const line = lineAt(field);
  const s = getSelection()!;
  if (!line || !s.focusNode) return;
  const rest = document.createRange();
  rest.selectNodeContents(line);
  rest.setStart(s.focusNode, s.focusOffset);
  const tail = rest.extractContents();
  const lines = paragraphsOf(text, say);
  // A list brings its own bullets or numbers, which take the place of a first one that waits.
  const list = lines.some((l) => levelOf(l) > 0 || /^\d+[.)] /.test(l.textContent ?? ''));
  if (list && 'empty' in field.dataset) setLevel(line, 0);
  const level = levelOf(line);
  // A title has no list, and words that are bold as they are take no more of it.
  if (field.ariaMultiLine === 'false') lines.forEach((l) => setLevel(l, 0));
  if (Number(getComputedStyle(field).fontWeight) >= 600)
    for (const l of lines) l.querySelectorAll('b').forEach((b) => b.replaceWith(...b.childNodes));
  if (!line.textContent && levelOf(lines[0]!) > 0) setLevel(line, levelOf(lines[0]!));
  line.querySelectorAll('br').forEach((br) => br.remove());
  line.append(...lines[0]!.childNodes);
  let last = line;
  for (const next of lines.slice(1)) {
    // More of a list, where the caret is in one.
    if (levelOf(next) === 0) setLevel(next, level);
    last.after(next);
    last = next;
  }
  last.querySelectorAll('br').forEach((br) => br.remove());
  const end = document.createTextNode('');
  last.append(end, tail);
  lines[0] = line;
  lines.forEach(hold);
  caret(end, 0);
}

/** A place in the field, as the way down to it. */
type Way = number[];

function wayTo(field: HTMLElement, node: Node | null, offset: number): Way {
  const way = [offset];
  for (let n = node; n && n !== field; n = n.parentNode)
    way.unshift([...n.parentNode!.childNodes].indexOf(n as ChildNode));
  return way;
}

function follow(field: HTMLElement, way: Way): [Node, number] {
  let node: Node = field;
  for (const i of way.slice(0, -1)) node = node.childNodes[i] ?? node;
  const most = node instanceof Text ? node.length : node.childNodes.length;
  return [node, Math.min(way.at(-1)!, most)];
}

interface Moment {
  nodes: Node[];
  from: Way;
  to: Way;
}

/** Typing within this long of the last is taken back with it, in milliseconds. */
const RUN = 800;

/** The field's own undo: the browser's knows nothing of bullets and pasted looks. */
export class Undo {
  private past: Moment[] = [];
  private future: Moment[] = [];
  private now: Moment;
  private last = { kind: '', at: 0 };

  constructor(private readonly field: HTMLElement) {
    this.now = this.moment();
  }

  private moment(): Moment {
    const s = getSelection();
    return {
      nodes: [...this.field.childNodes].map((n) => n.cloneNode(true)),
      from: wayTo(this.field, s?.anchorNode ?? null, s?.anchorOffset ?? 0),
      to: wayTo(this.field, s?.focusNode ?? null, s?.focusOffset ?? 0),
    };
  }

  /** Something changed. One `kind` in quick succession is one step; none is always its own. */
  did(kind = ''): void {
    const at = Date.now();
    if (!kind || kind !== this.last.kind || at - this.last.at > RUN) this.past.push(this.now);
    this.last = { kind, at };
    this.future = [];
    this.now = this.moment();
  }

  private turn(from: Moment[], to: Moment[]): boolean {
    const back = from.pop();
    if (!back) return false;
    to.push(this.now);
    this.now = back;
    this.last = { kind: '', at: 0 };
    this.field.replaceChildren(...back.nodes.map((n) => n.cloneNode(true)));
    getSelection()?.setBaseAndExtent(
      ...follow(this.field, back.from),
      ...follow(this.field, back.to),
    );
    return true;
  }

  undo(): boolean {
    return this.turn(this.past, this.future);
  }

  redo(): boolean {
    return this.turn(this.future, this.past);
  }
}

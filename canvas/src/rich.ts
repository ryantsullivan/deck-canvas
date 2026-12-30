// The light text markup as it looks on the slide, for typing in place: paragraphs of real bold,
// accent and bullets in an editable element, read from the markup and written back to it.

import { tokens } from './markup';

/** A tag in a line that sets the words in it another way, or that is a mark when it holds none. */
export interface Tag {
  /** The opening tag as it is written. */
  open: string;
  /** Which one it is in the text, counted as the deck model counts them. */
  nth?: number;
}

/** A stretch of a line with one look. */
interface Span {
  text: string;
  bold: boolean;
  accent: boolean;
  /** The citation this is the value of, as it is written: `{{fact:hours}}`. */
  cites?: string;
  /** The tags around it, the outer one first. */
  tags: Tag[];
}

const alike = (a: Tag[], b: Tag[]) => a.length === b.length && a.every((t, i) => t === b[i]);

/** Whether the light markup has a sign of its own for a tag. */
const signed = (tag: string) => /^<(b|strong)>$|^<span class="accent">$|\sdata-fact=/.test(tag);

/** The looks in a line. `count` says how many tags came before it in the text. */
function spans(line: string, count = { tags: 0 }): Span[] {
  const out: Span[] = [];
  let [bold, accent] = [false, false];
  let tags: Tag[] = [];
  let bareTag = false;
  const add = (text: string, cites?: string) => {
    const last = out.at(-1);
    const joins = !cites && last && !last.cites && alike(last.tags, tags) && last.text && text;
    if (joins && last.bold === bold && last.accent === accent) last.text += text;
    else out.push({ text, bold, accent, tags, ...(cites ? { cites } : {}) });
  };
  for (const t of tokens(line)) {
    if (t.kind === 'bold') bold = t.on;
    else if (t.kind === 'accent') accent = t.on;
    else if (t.kind === 'open') {
      tags = [...tags, { open: t.tag, ...(signed(t.tag) ? {} : { nth: count.tags++ }) }];
    } else if (t.kind === 'close') {
      // A mark has no words, and still stands in its place.
      if (bareTag) add('');
      tags = tags.slice(0, -1);
    } else if ('text' in t) add(t.text, t.kind === 'cites' ? t.text : undefined);
    bareTag = t.kind === 'open';
  }
  return out;
}

const LEVELS = 9;

/**
 * Whether words are written from the right, going by their first letter, as the deck model has it
 * (crates/deck-model/src/markup.rs).
 */
export function fromRight(text: string): boolean {
  const first = /\p{Alphabetic}/u.exec(text)?.[0];
  return !!first && /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufeff]/.test(first);
}

/** How the words in a tag look, in CSS, and how wide a mark is. */
export type LookOf = (tag: Tag) => Partial<CSSStyleDeclaration>;

/** The element a tag is while its words are typed. */
function tagged(tag: Tag, look: LookOf): HTMLElement {
  const el = document.createElement('span');
  el.dataset.tag = tag.open;
  if (tag.nth !== undefined) el.dataset.nth = String(tag.nth);
  Object.assign(el.style, look(tag));
  return el;
}

/** The element's paragraphs for `text`; `say` gives the words of a citation, or itself. */
export function paragraphsOf(
  text: string,
  say: (cited: string) => string,
  look: LookOf = () => ({}),
): HTMLElement[] {
  const count = { tags: 0 };
  return text.split(/\r?\n/).map((line) => {
    const [, indent, item] = /^( *)- (.*)$/.exec(line) ?? [];
    const p = document.createElement('div');
    if (item !== undefined) p.dataset.level = String(Math.min(indent!.length >> 1, LEVELS - 1) + 1);
    /** The tags that are open, and the element each is. */
    let open: { tag: Tag; el: HTMLElement }[] = [];
    for (const s of spans(item ?? line, count)) {
      let node: Node = document.createTextNode(s.text);
      const said = s.cites && say(s.cites);
      if (said && said !== s.cites) {
        // A cited number is one thing: it can be deleted, but not made to say something else.
        const cited = document.createElement('span');
        cited.dataset.cites = s.cites;
        cited.contentEditable = 'false';
        cited.textContent = said;
        node = cited;
      }
      if (s.accent) {
        const accent = document.createElement('span');
        accent.dataset.accent = '';
        accent.append(node);
        node = accent;
      }
      if (s.bold) {
        const bold = document.createElement('b');
        bold.append(node);
        node = bold;
      }
      open = open.slice(0, open.findLastIndex(({ tag }, i) => s.tags[i] === tag) + 1);
      for (const tag of s.tags.slice(open.length)) {
        const el = tagged(tag, look);
        (open.at(-1)?.el ?? p).append(el);
        open = [...open, { tag, el }];
      }
      if (s.text === '' && !s.cites && open.length > 0) {
        // A mark: it can be deleted, and has no words.
        const { el } = open.at(-1)!;
        el.dataset.mark = '';
        el.contentEditable = 'false';
      } else (open.at(-1)?.el ?? p).append(node);
    }
    // An empty line needs something in it to have a height.
    if (!p.firstChild) p.append(document.createElement('br'));
    return p;
  });
}

/** What would be read as a tag, or as a backslash that keeps a marker. */
const TAGLIKE = /<(?=\/?(?:span|b|strong|i|em|a)[\s>])|\\(?=\*\*|\[\[|\]\]|<|\\)/g;

/** A line of spans with its marks. With `kept`, marks in its words are only characters. */
function written(all: Span[], kept = false): string {
  let line = '';
  let [bold, accent] = [false, false];
  let tags: Tag[] = [];
  const close = (upTo: number) => {
    for (const tag of tags.slice(upTo).reverse()) line += `</${/^<(\w+)/.exec(tag.open)![1]}>`;
    tags = tags.slice(0, upTo);
  };
  const turn = (b: boolean, a: boolean) => {
    if (accent && !a) line += ']]';
    if (bold !== b) line += '**';
    if (!accent && a) line += '[[';
    [bold, accent] = [b, a];
  };
  for (const s of all) {
    const shared = s.tags.findIndex((tag, i) => tags[i] !== tag);
    close(shared < 0 ? s.tags.length : shared);
    turn(s.bold, s.accent);
    for (const tag of s.tags.slice(tags.length)) line += tag.open;
    ({ tags } = s);
    const words = s.cites ? s.text : s.text.replace(TAGLIKE, '\\$&');
    line += kept && !s.cites ? words.replace(/\*\*|\[\[|\]\]/g, '\\$&') : words;
  }
  close(0);
  turn(false, false);
  return line;
}

/** Whether a line reads back as the spans it was written from. */
function sound(all: Span[], line: string): boolean {
  const flat = (list: Span[]) =>
    list.flatMap((s) => {
      const look = `${s.bold ? 'b' : ''}${s.accent ? 'a' : ''}${s.tags.map((t) => t.open).join('')}`;
      return s.text ? [...s.text].map((c) => c + look) : [look];
    });
  return flat(all).join() === flat(spans(line)).join();
}

/** A span without marks in its words that have no partner there: a pair is someone typing markup. */
function unpaired(s: Span): Span {
  const stars = s.text.split('**');
  let { text } = s;
  if (s.bold) text = stars.join('');
  else if (stars.length % 2 === 0) text = stars.slice(0, -1).join('**') + stars.at(-1);
  if (s.accent) text = text.replace(/\[\[|\]\]/g, '');
  else if (!/\[\[.*\]\]/.test(text)) text = text.replace(/\[\[|\]\]/g, '');
  return { ...s, text };
}

const LETTER = /[\p{L}\p{N}]/u;

/** A line of markup after its plain words were retyped: what was not touched keeps its look. */
export function retyped(line: string, was: string, now: string): string {
  const [, marker, item] = /^( *- )(.*)$/.exec(line) ?? [];
  if (marker) return now && marker + retyped(item!, was, now);
  const all = spans(line);
  // Several lines are not one.
  if (all.map((s) => s.text).join('') !== was) return now;
  const least = Math.min(was.length, now.length);
  let head = 0;
  while (head < least && was[head] === now[head]) head++;
  let tail = 0;
  while (tail < least - head && was.at(-1 - tail) === now.at(-1 - tail)) tail++;
  // A letter two words happen to share does not take the look of one into the other.
  const splits = (text: string, at: number) =>
    LETTER.test(text[at - 1] ?? '') && LETTER.test(text[at] ?? '');
  while (head > 0 && (splits(was, head) || splits(now, head))) head--;
  while (tail > 0 && (splits(was, was.length - tail) || splits(now, now.length - tail))) tail--;
  const part = (from: number, to: number) => {
    let at = 0;
    return all.flatMap(({ text, bold, accent, tags }) => {
      const cut = text.slice(Math.max(0, from - at), Math.max(0, to - at));
      at += text.length;
      return cut ? [{ text: cut, bold, accent, tags }] : [];
    });
  };
  const [before, after] = [part(0, head), part(was.length - tail, was.length)];
  // New words look like the ones they replace, when those had one look, or else like the ones they
  // follow.
  const gone = part(head, was.length - tail);
  const like = gone.length === 0 ? (before.at(-1) ?? after[0]) : gone.length === 1 && gone[0];
  const { bold, accent, tags } = like || { bold: false, accent: false, tags: [] };
  const text = now.slice(head, now.length - tail);
  const next = [...before, ...(text ? [{ text, bold, accent, tags }] : []), ...after];
  const marked = written(next);
  return sound(next, marked) ? marked : written(next.map(unpaired));
}

const BLOCKS = /^(DIV|P|LI|UL|OL|H[1-6])$/;

interface Written {
  /** How far in a bullet is; 0 for a plain line. */
  level: number;
  spans: Span[];
}

function linesWritten(lines: Written[], kept = false): string {
  return lines
    .map(({ level, spans: all }) => {
      const bullet = level > 0 ? `${'  '.repeat(level - 1)}- ` : '';
      const line = written(all, kept);
      // A dash that starts a line would make it a bullet.
      if (level === 0 && /^ *- /.test(line)) return `\\${line.trimStart()}`;
      // Marks that are only words can pair with the ones that say how words look.
      return bullet + (sound(all, line) ? line : written(all.map(unpaired)));
    })
    .join('\n');
}

/** What is in the editable element, as markup. */
export function markupOf(root: HTMLElement): string {
  const lines: Written[] = [];
  let open = false;
  const start = (level: number) => {
    lines.push({ level, spans: [] });
    open = true;
  };
  const add = (span: Span) => {
    if (!open) start(0);
    lines.at(-1)!.spans.push(span);
  };
  const known = new Map<Node, Tag>();
  const walk = (
    node: Node,
    look: { bold: boolean; accent: boolean; level: number; tags: Tag[] },
  ) => {
    if (node instanceof Text) {
      node.data.split('\n').forEach((text, i) => {
        if (i > 0) start(look.level);
        if (text) add({ text, bold: look.bold, accent: look.accent, tags: look.tags });
      });
      return;
    }
    if (!(node instanceof HTMLElement)) return;
    if (node.dataset.cites) {
      const { cites } = node.dataset;
      add({ text: cites, cites, bold: look.bold, accent: look.accent, tags: look.tags });
      return;
    }
    if (node.tagName === 'BR') {
      // The one that ends a line only holds it open; one with more after it breaks the line.
      if (node.nextSibling) start(look.level);
      else if (!open) start(look.level);
      return;
    }
    let { tags } = look;
    if (node.dataset.tag !== undefined) {
      const tag = known.get(node) ?? { open: node.dataset.tag };
      known.set(node, tag);
      tags = [...tags, tag];
      if (node.dataset.mark !== undefined)
        return add({ text: '', bold: look.bold, accent: look.accent, tags });
    }
    const weight = node.dataset.tag === undefined ? node.style.fontWeight : '';
    const inner = {
      tags,
      bold: weight
        ? weight === 'bold' || Number(weight) >= 600
        : look.bold || node.tagName === 'B' || node.tagName === 'STRONG',
      accent: look.accent || node.dataset.accent !== undefined,
      level: look.level,
    };
    if (BLOCKS.test(node.tagName)) {
      inner.level = Number(node.dataset.level ?? 0);
      // A block around other blocks is not a line itself.
      if (![...node.children].some((c) => BLOCKS.test(c.tagName))) start(inner.level);
    }
    node.childNodes.forEach((c) => walk(c, inner));
    if (BLOCKS.test(node.tagName)) open = false;
  };
  root.childNodes.forEach((c) => walk(c, { bold: false, accent: false, level: 0, tags: [] }));
  return linesWritten(lines, root.dataset.kept !== undefined);
}

/** What starts a line of its own on a page elsewhere. */
const OWN_LINE =
  /^(ADDRESS|ARTICLE|ASIDE|BLOCKQUOTE|DD|DIV|DL|DT|FIGCAPTION|FIGURE|FOOTER|H[1-6]|HEADER|LI|MAIN|OL|P|PRE|SECTION|TABLE|TR|UL)$/;
const NO_WORDS = /^(HEAD|NOSCRIPT|SCRIPT|STYLE|TEMPLATE|TITLE)$/;

/**
 * Words copied from a page or a document as markup, with their bullets, levels and bold; null when
 * they have none of those, and so are the same as plain text. A numbered list keeps its numbers as
 * words, as the markup has none of its own.
 */
export function markupFrom(html: string): string | null {
  if (!html) return null;
  const lines: (Written & { number?: string })[] = [];
  let open = false;
  /** What the next line is, until there are words for it. */
  let next: { level: number; number?: string } = { level: 0 };
  let [listed, bolded] = [false, false];
  const add = (text: string, bold: boolean) => {
    const last = lines.at(-1);
    const words = text.replace(/\s+/g, ' ');
    if (!open || !last) {
      if (!words.trim()) return;
      lines.push({ ...next, spans: [{ text: words.trimStart(), bold, accent: false, tags: [] }] });
      open = true;
      // What follows in the same item is a line under it.
      next = { level: next.level };
    } else {
      const spaced = last.spans.at(-1)!.text.endsWith(' ') ? words.trimStart() : words;
      if (spaced) last.spans.push({ text: spaced, bold, accent: false, tags: [] });
    }
    if (bold && words.trim()) bolded = true;
  };
  const walk = (node: Node, look: { bold: boolean; level: number; pre: boolean }) => {
    if (node instanceof Text) {
      // Code and the like has its lines in the words.
      return (look.pre ? node.data.split('\n') : [node.data]).forEach((words, i) => {
        if (i > 0 && look.level === 0) open = false;
        add(i > 0 && look.level > 0 ? ` ${words}` : words, look.bold);
      });
    }
    if (!(node instanceof HTMLElement) || NO_WORDS.test(node.tagName)) return;
    const { tagName: tag } = node;
    const style = node.getAttribute('style') ?? '';
    // Word writes the bullet or the number of an item as words beside it.
    if (/mso-list:\s*ignore/i.test(style)) {
      const marker = node.textContent!.trim();
      if (/^\(?[\p{L}\d]{1,4}[.)]/u.test(marker)) next.number = marker;
      return;
    }
    if (tag === 'BR') {
      // Within an item it is a space, as the item is one line of the list.
      if (look.level > 0) add(' ', look.bold);
      else open = false;
      return;
    }
    const weight = node.style.fontWeight;
    const inner = {
      bold: weight
        ? /^bold/.test(weight) || Number(weight) >= 600
        : look.bold || tag === 'B' || tag === 'STRONG',
      level: look.level,
      pre: node.style.whiteSpace
        ? /^(pre|break)/.test(node.style.whiteSpace)
        : look.pre || tag === 'PRE',
    };
    const own = OWN_LINE.test(tag);
    if (own) open = false;
    const word = /mso-list:[^;]*\blevel(\d)/i.exec(style);
    if (tag === 'UL' || tag === 'OL') inner.level += 1;
    else if (tag === 'LI') {
      const list = node.parentElement!;
      const items = [...list.children].filter((c) => c.tagName === 'LI');
      inner.level = Math.max(1, Number(node.ariaLevel) || look.level);
      const from = Number(list.getAttribute('start') ?? 1);
      next = {
        level: inner.level,
        ...(list.tagName === 'OL' ? { number: `${from + items.indexOf(node)}.` } : {}),
      };
      listed = true;
    } else if (word) {
      inner.level = Number(word[1]);
      next = { level: inner.level };
      listed = true;
    } else if (own && look.level === 0) next = { level: 0 };
    node.childNodes.forEach((c) => walk(c, inner));
    // What comes after a list is not in it.
    if (tag === 'UL' || tag === 'OL' || tag === 'LI') next = { level: look.level };
    // The next cell of a row is another word.
    if (tag === 'TD' || tag === 'TH') add(' ', false);
    if (own) open = false;
  };
  const page = new DOMParser().parseFromString(html, 'text/html');
  walk(page.body, { bold: false, level: 0, pre: false });
  if (lines.length === 0 || !(listed || bolded)) return null;
  // The part of a list that was picked starts at the first level.
  const least = Math.min(...lines.flatMap((l) => (l.level > 0 ? [l.level] : [])));
  return linesWritten(
    lines.map(({ level, number, spans: all }) => {
      const last = all.at(-1)!;
      const ended = [...all.slice(0, -1), { ...last, text: last.text.trimEnd() }];
      const at = level > 0 ? level - least + 1 : 0;
      if (!number) return { level: at, spans: ended };
      const first = { text: `${number} `, bold: false, accent: false, tags: [] };
      // On the first level the number stands where a bullet would.
      return { level: at > 1 ? at : 0, spans: [first, ...ended] };
    }),
  );
}

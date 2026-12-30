// The light text markup (crates/deck-model/src/markup.rs): `**semibold**`, `[[accent]]`, bullets, facts,
// tags that stand in a line, and a backslash before a marker that is only characters.

/** A piece of a line: words, or where a look starts or ends. */
export type Token =
  | { kind: 'text'; text: string }
  | { kind: 'cites'; text: string }
  | { kind: 'bold' | 'accent'; on: boolean }
  /** An opening tag as it is written, and the closing one. */
  | { kind: 'open'; tag: string }
  | { kind: 'close' };

const CITATION = /^\{\{fact:[^{}\s]+\}\}/;
const TAG = /^<(span|b|strong|i|em|a)(?=[\s>])[^>]*>/;
const KEPT = ['**', '[[', ']]', '<', '- ', '\\'];

/** The pieces of a line, read as the deck model reads them: a marker counts only with its partner. */
export function tokens(line: string): Token[] {
  const out: Token[] = [];
  const add = (text: string) => {
    const last = out.at(-1);
    if (last?.kind === 'text') last.text += text;
    else out.push({ kind: 'text', text });
  };
  let [bold, accent] = [false, false];
  const open: string[] = [];
  for (let rest = line; rest;) {
    const kept = rest[0] === '\\' && KEPT.find((m) => rest.startsWith(m, 1));
    const cited = CITATION.exec(rest)?.[0];
    const [tag, name] = TAG.exec(rest) ?? [];
    const closing = open.length > 0 ? `</${open.at(-1)}>` : undefined;
    let taken = 1;
    if (kept && (kept !== '- ' || rest.length === line.length)) {
      add(kept);
      taken += kept.length;
    } else if (rest.startsWith('**') && (bold || rest.includes('**', 2))) {
      out.push({ kind: 'bold', on: (bold = !bold) });
      taken = 2;
    } else if (accent ? rest.startsWith(']]') : rest.startsWith('[[') && rest.includes(']]', 2)) {
      out.push({ kind: 'accent', on: (accent = !accent) });
      taken = 2;
    } else if (cited) {
      out.push({ kind: 'cites', text: cited });
      taken = cited.length;
    } else if (tag && rest.includes(`</${name}>`, tag.length - 1)) {
      open.push(name!);
      out.push({ kind: 'open', tag });
      taken = tag.length;
    } else if (closing && rest.startsWith(closing)) {
      open.pop();
      out.push({ kind: 'close' });
      taken = closing.length;
    } else add(rest[0]!);
    rest = rest.slice(taken);
  }
  return out;
}

/** The words of a line without what says how they look. */
export const bare = (line: string): string =>
  tokens(line)
    .map((t) => (t.kind === 'text' || t.kind === 'cites' ? t.text : ''))
    .join('');

interface Line {
  /** The line without its marks. */
  text: string;
  bold: boolean[];
  /** For each place in the marked line, its place in the plain one. */
  at: number[];
}

/** Read a line's marks as the deck model does: one with no partner later in the line is plain text. */
function read(line: string): Line {
  const out: Line = { text: '', bold: [], at: [] };
  let on = false;
  for (let i = 0; i < line.length;) {
    // A backslash keeps the marks after it as the characters they are.
    if (line.startsWith('\\**', i)) {
      for (const c of '\\**') {
        out.at.push(out.text.length);
        out.text += c;
        out.bold.push(on);
      }
      i += 3;
      continue;
    }
    if (line.startsWith('**', i) && (on || line.includes('**', i + 2))) {
      out.at.push(out.text.length, out.text.length);
      on = !on;
      i += 2;
      continue;
    }
    out.at.push(out.text.length);
    out.text += line[i]!;
    out.bold.push(on);
    i += 1;
  }
  out.at.push(out.text.length);
  return out;
}

/** The line with its marks, and for each place in the plain line its place in this one. */
function write({ text, bold }: Line): { line: string; at: { start: number; end: number }[] } {
  let line = '';
  const at: { start: number; end: number }[] = [];
  for (let i = 0; i <= text.length; i++) {
    const end = line.length;
    if (!!bold[i] !== !!bold[i - 1]) line += '**';
    at.push({ start: line.length, end });
    line += text[i] ?? '';
  }
  return { line, at };
}

/** Text in the light markup as the deck model reads it: each line's bullet level and its words. */
export function paragraphs(
  text: string,
): { bullet: number; runs: { text: string; bold: boolean }[] }[] {
  return text.split(/\r?\n/).map((line) => {
    const [, indent, item] = /^( *)- (.*)$/.exec(line) ?? [];
    const bullet = item === undefined ? 0 : Math.min(indent!.length >> 1, 8) + 1;
    const runs: { text: string; bold: boolean }[] = [];
    let bold = false;
    for (const t of tokens(item ?? line)) {
      if (t.kind === 'bold') bold = t.on;
      if (t.kind !== 'text' && t.kind !== 'cites') continue;
      const last = runs.at(-1);
      if (last && last.bold === bold) last.text += t.text;
      else runs.push({ text: t.text, bold });
    }
    return { bullet, runs };
  });
}

/** The words without their marks. */
export function plain(text: string): string {
  return paragraphs(text)
    .map((p) => p.runs.map((r) => r.text).join(''))
    .join('\n');
}

/** Make the words from `from` to `to` semibold, or plain when they all are; and where they are now. */
export function emphasise(
  value: string,
  from: number,
  to: number,
): { value: string; from: number; to: number } {
  let offset = 0;
  const lines = value.split('\n').map((raw) => {
    const line = read(raw);
    const start = offset;
    offset += raw.length + 1;
    const place = (n: number) => line.at[Math.min(Math.max(0, n - start), raw.length)]!;
    // A bullet's marker stays as it is, and a line outside the words has none of them.
    const marker = /^\s*(?:- )?/.exec(line.text)![0].length;
    const outside = to < start || from > start + raw.length;
    return { line, outside, from: Math.max(marker, place(from)), to: place(to) };
  });
  const picked = lines.filter((l) => !l.outside && l.to > l.from);
  if (picked.length === 0) return { value, from, to };
  const each = (l: (typeof lines)[number]) =>
    Array.from({ length: l.to - l.from }, (_, i) => l.from + i);
  const word = (l: (typeof lines)[number], i: number) => l.line.text[i]!.trim() !== '';
  const plain = picked.every((l) => each(l).every((i) => l.line.bold[i] || !word(l, i)));
  for (const l of picked) for (const i of each(l)) l.line.bold[i] = !plain;

  let done = 0;
  let [start, end] = [from, to];
  let sound = true;
  const out = lines.map((l) => {
    const { line, at } = write(l.line);
    // Asterisks that are only text can pair with the new marks and change what the line says.
    const back = read(line);
    sound &&= back.text === l.line.text && back.bold.every((b, i) => b === l.line.bold[i]);
    if (l === picked[0]) start = done + at[l.from]!.start;
    if (l === picked.at(-1)) end = done + at[l.to]!.end;
    done += line.length + 1;
    return line;
  });
  return sound ? { value: out.join('\n'), from: start, to: end } : { value, from, to };
}

/** Whether every word is semibold. */
export function isBold(text: string): boolean {
  const words = paragraphs(text).flatMap((p) => p.runs.filter((r) => r.text.trim()));
  return words.length > 0 && words.every((r) => r.bold);
}

/** All of the words semibold, or none of them. */
export function setBold(text: string, bold: boolean): string {
  return isBold(text) === bold ? text : emphasise(text, 0, text.length).value;
}

const BULLET = /^ *- /;

/** Whether every line with words is a bullet. */
export function isList(text: string): boolean {
  const lines = text.split('\n').filter((line) => line.trim());
  return lines.length > 0 && lines.every((line) => BULLET.test(line));
}

/** Every line with words as a bullet, or as a plain line. */
export function setList(text: string, list: boolean): string {
  return text
    .split('\n')
    .map((line) => {
      if (!line.trim() || (list && BULLET.test(line))) return line;
      return list ? `- ${line}` : line.replace(BULLET, '');
    })
    .join('\n');
}

// The cells behind a chart or a table, and changing them. A chart's first row names its series and
// its first column its categories; everything else there is a number. A table's cells are text.
import { rowsOf } from './cells';
import type { Element } from './deck';

export type Rows = unknown[][];

/** Where a cell is, counted from nothing. */
export interface At {
  row: number;
  column: number;
}

/** The chart or table whose cells can be shown. */
export function hasData(e: Element | undefined): boolean {
  return e?.type === 'chart' || e?.type === 'table';
}

/** The file a chart reads its data from, when it does not hold it. */
export function csvOf(e: Element): string | undefined {
  const data = e.data as { csv?: string } | undefined;
  return e.type === 'chart' ? data?.csv : undefined;
}

/** The fewest rows and columns that still make a chart or a table. */
export function least(e: Element): { rows: number; columns: number } {
  return e.type === 'chart'
    ? { rows: 2, columns: 1 + numbersOf(e.chart).length }
    : { rows: 1, columns: 1 };
}

/** The columns of numbers a kind of chart needs, by the name a missing one is given. */
function numbersOf(kind: unknown): string[] {
  if (kind === 'scatter') return ['Across', 'Up'];
  if (kind === 'bubble') return ['Across', 'Up', 'Size'];
  return ['Series'];
}

/** Whether a chart needs more columns of numbers to be drawn as another kind. */
export function asksMore(e: Element, kind: string): boolean {
  const rows = rowsIn(e);
  const width = rows[0]?.length ?? 0;
  return csvOf(e) === undefined && rows.length > 0 && width <= numbersOf(kind).length;
}

const isTotal = (cell: unknown) => /^\s*total\s*$/i.test(textOfCell(cell));

/**
 * What the rows of a waterfall add up to before `row`; null where one of them is no number that is known
 * here, such as a cited one.
 */
function sumBefore(rows: Rows, row: number): number | null {
  let sum = 0;
  for (const cells of rows.slice(1, row)) {
    const cell = textOfCell(cells[1]).trim();
    if (isTotal(cell) || cell === '') continue;
    // The chart leaves out a number that is written with spaces.
    const value = /\s/.test(cell) ? null : numberIn(cell);
    if (value === null) return null;
    // Without what adding decimals leaves behind.
    sum = Math.round((sum + value) * 1e9) / 1e9;
  }
  return sum;
}

/** Whether a row of a waterfall shows the sum so far, and whether that can be changed. */
export function totalAt(e: Element, row: number): { on: boolean; can: boolean } {
  const rows = rowsIn(e);
  const on = e.chart === 'waterfall' && row > 0 && isTotal(rows[row]?.[1]);
  const drawn = csvOf(e) === undefined && row > 1 && (rows[row]?.length ?? 0) > 1;
  return { on, can: drawn && (!on || sumBefore(rows, row) !== null) };
}

/**
 * Let a row of a waterfall show the sum so far, or hold a number of its own: the one it `had` before,
 * or else that sum.
 */
export function withTotal(e: Element, row: number, on: boolean, had?: unknown): Element {
  const rows = rowsIn(e);
  const value = on ? 'total' : (had ?? sumBefore(rows, row) ?? 'total');
  return withRows(
    e,
    rows.map((r, i) => (i === row ? r.with(1, value) : r)),
  );
}

/** A waterfall whose last row is what the others add up to ends in a total, not in that again. */
export function withEnd(e: Element): Element {
  const rows = rowsIn(e);
  const last = rows.length - 1;
  const value = rows[last]?.[1];
  const drawn = e.chart === 'waterfall' && csvOf(e) === undefined && last >= 4;
  if (!drawn || !value || rows.some((r) => isTotal(r[1]))) return e;
  return value === sumBefore(rows, last) ? withTotal(e, last, true) : e;
}

/**
 * What to change to draw a chart as another kind, with empty columns where it needs more. Only a
 * waterfall has totals; the others have the numbers those stand for.
 */
export function asKind(e: Element, kind: string): Record<string, unknown> {
  const held = rowsIn(e);
  if (csvOf(e) !== undefined || held.length === 0) return { chart: kind };
  if (kind === 'waterfall' && e.chart !== kind && !asksMore(e, kind)) {
    const now = { ...e, chart: kind };
    const next = withEnd(now);
    return next === now ? { chart: kind } : { chart: kind, data: next.data };
  }
  const totals = e.chart === 'waterfall' && kind !== e.chart && held.some((r) => isTotal(r[1]));
  const rows = totals
    ? held.map((r, i) => (i > 0 && isTotal(r[1]) ? r.with(1, sumBefore(held, i) ?? r[1]) : r))
    : held;
  if (!asksMore(e, kind)) return { chart: kind, ...(totals ? { data: { rows } } : {}) };
  const names = ['', ...numbersOf(kind)];
  const width = rows[0]?.length ?? 0;
  const missing = names.slice(width);
  return {
    chart: kind,
    data: { rows: rows.map((r, i) => [...r, ...missing.map((name) => (i === 0 ? name : null))]) },
  };
}

/** Rows as they are, all as long as the longest. */
function squared(rows: Rows, blank: unknown): Rows {
  const width = Math.max(1, ...rows.map((r) => r.length));
  return rows.map((r) => [...r, ...Array<unknown>(width - r.length).fill(blank)]);
}

const blankOf = (e: Element): unknown => (e.type === 'chart' ? null : '');

/** The cells an element holds itself. */
export function rowsIn(e: Element): Rows {
  const held = e.type === 'chart' ? (e.data as { rows?: Rows } | undefined)?.rows : e.rows;
  return squared(Array.isArray(held) ? (held as Rows) : [], blankOf(e));
}

/** A cell of a table that has looks of its own beside its words. */
interface Looked {
  text?: string;
  across?: number;
  down?: number;
  [look: string]: unknown;
}

const looked = (value: unknown): value is Looked => typeof value === 'object' && value !== null;

/** The look of a cell for a new one beside it, which takes no more than one place. */
const blankLike = (value: unknown): unknown => {
  if (!looked(value)) return '';
  const { across: _wide, down: _tall, ...look } = value;
  return { ...look, text: '' };
};

/** A cell as it is typed. */
export function textOfCell(value: unknown): string {
  if (looked(value)) return value.text ?? '';
  return value === null || value === undefined ? '' : String(value);
}

/** Whether a chart has a number where it needs one, or nothing. */
export function reads(e: Element, { row, column }: At, value: unknown): boolean {
  if (e.type !== 'chart' || row === 0 || column === 0) return true;
  const text = textOfCell(value).trim();
  // A waterfall draws the sum so far where a row says so.
  if (e.chart === 'waterfall' && column === 1 && /^total$/i.test(text)) return true;
  // A cited number is in facts.json.
  if (/^\{\{fact:[^}]+\}\}$/.test(text)) return true;
  return text === '' || typeof value === 'number' || (!/\s/.test(text) && numberIn(text) !== null);
}

/** A number as it is written, with commas or spaces only where they set off thousands. */
function numberIn(text: string): number | null {
  const written = /^[+-]?(\d{1,3}([,\s]\d{3})+|\d+)?(\.\d*)?(e[+-]?\d+)?$/i;
  if (!written.test(text) || !/^[+-]?\.?\d/.test(text)) return null;
  const n = Number(text.replace(/[,\s]/g, ''));
  return Number.isFinite(n) ? n : null;
}

/** What was typed or pasted in a cell, as the element keeps it: a number where a chart has one. */
export function valueOf(e: Element, { row, column }: At, typed: string): unknown {
  // The line break some programs put after a copied cell is not part of it.
  if (e.type !== 'chart') return typed.replace(/[\r\n]+$/, '');
  const text = typed.trim();
  if (row === 0 || column === 0) return text;
  if (text === '') return null;
  // As spreadsheets show them: 1,200 or $1,200 or 62% or (300).
  const plain = text
    .replace(/^\((.+)\)$/, '-$1')
    .replace('\u2212', '-')
    .replace(/^([+-]?)\s*[$€£]\s*/, '$1')
    .replace(/\s*[%€£$]$/, '');
  return numberIn(plain) ?? text;
}

/** A growth arrow of a chart, between two categories. */
export interface Growth {
  from: string;
  to: string;
  series?: string;
  label?: string;
}

/** The element with other cells. What a category carries (a highlight, a growth arrow) follows it
 * to a new name, and goes with it. */
export function withRows(e: Element, rows: Rows, renamed?: { from: string; to: string }): Element {
  if (e.type !== 'chart') {
    const { widths, ...rest } = e;
    const same = Array.isArray(widths) && widths.length === rows[0]?.length;
    return {
      ...rest,
      ...(same ? { widths } : {}),
      rows: rows.map((r) => r.map((c) => (looked(c) ? c : textOfCell(c)))),
    };
  }
  const next: Element = { ...e, data: { rows } };
  const names = new Set(rows.slice(1).map((r) => textOfCell(r[0])));
  const series = new Set((rows[0] ?? []).slice(1).map(textOfCell));
  const now = (name: string, all = names) =>
    name === renamed?.from && !all.has(name) ? renamed.to : name;
  const keep = (field: string, kept: unknown[]) => {
    if (kept.length > 0) next[field] = kept;
    else delete next[field];
  };
  if (Array.isArray(e.highlight)) {
    keep(
      'highlight',
      (e.highlight as string[]).map((name) => now(name)).filter((name) => names.has(name)),
    );
  }
  if (Array.isArray(e.growth)) {
    keep(
      'growth',
      (e.growth as Growth[])
        .map((g) => ({
          ...g,
          from: now(g.from),
          to: now(g.to),
          ...(g.series === undefined ? {} : { series: now(g.series, series) }),
        }))
        .filter(
          (g) =>
            names.has(g.from) &&
            names.has(g.to) &&
            (g.series === undefined || series.has(g.series)),
        ),
    );
  }
  return next;
}

/** Put cells in from `at` on, with new rows and columns where they reach past the last ones. */
export function setCells(e: Element, at: At, typed: string[][]): Element {
  const rows = rowsIn(e);
  const blank = blankOf(e);
  const width = Math.max(rows[0]?.length ?? 1, at.column + Math.max(...typed.map((r) => r.length)));
  while (rows.length < at.row + typed.length) rows.push([]);
  const next = rows.map((r) => [...r, ...Array<unknown>(width - r.length).fill(blank)]);
  typed.forEach((line, i) =>
    line.forEach((text, j) => {
      const cell = { row: at.row + i, column: at.column + j };
      const [was, now] = [next[cell.row]![cell.column], valueOf(e, cell, text)];
      next[cell.row]![cell.column] = looked(was) ? { ...was, text: now } : now;
    }),
  );
  // A category in the first column, or a series in the first row.
  const one =
    typed.length === 1 && (at.row > 0 ? at.column === 0 : at.column > 0 && typed[0]!.length === 1);
  const renamed = one && {
    from: textOfCell(rows[at.row]![at.column]),
    to: textOfCell(next[at.row]![at.column]),
  };
  const made = withRows(e, uncovered(next), renamed || undefined);
  const units = e.type === 'chart' && !e.units && unitsOf(rows, at, typed);
  return units ? { ...made, units } : made;
}

const SIGNED = /^[(+\-\u2212]*\s*([$€£])?\s*[+\-\u2212]?[\d.,\s]+([%€£$])?\)?$/;

/**
 * The currency or percent sign that every number pasted carries, which a chart says for all of them.
 * None when the chart holds other numbers, which it would be wrong for, or for one cell alone.
 */
function unitsOf(rows: unknown[][], at: At, typed: string[][]): string | undefined {
  const others = rows.some((r, i) =>
    r.some(
      (cell, j) =>
        i > 0 &&
        j > 0 &&
        textOfCell(cell).trim() !== '' &&
        typed[i - at.row]?.[j - at.column] === undefined,
    ),
  );
  if (others) return undefined;
  const signs = typed.flatMap((line, i) =>
    at.row + i === 0
      ? []
      : line
          .filter((text, j) => at.column + j > 0 && text.trim() !== '')
          .map((text) => SIGNED.exec(text.trim())?.slice(1).join('')),
  );
  return signs.length > 1 && new Set(signs).size === 1 ? signs[0] || undefined : undefined;
}

/** Each cell that reaches over others, with how far. What it covers is not drawn. */
function reaching(rows: Rows) {
  const covered = new Set<string>();
  const out: { row: number; column: number; down: number; across: number; cell: Looked }[] = [];
  rows.forEach((r, row) =>
    r.forEach((cell, column) => {
      if (covered.has(`${row},${column}`) || !looked(cell)) return;
      const { down = 1, across = 1 } = cell;
      if (down <= 1 && across <= 1) return;
      out.push({ row, column, down, across, cell });
      for (let i = 0; i < Math.min(down, rows.length - row); i++)
        for (let j = 0; j < Math.min(across, r.length - column); j++)
          covered.add(`${row + i},${column + j}`);
    }),
  );
  return out;
}

/** A cell that reaches over so many rows and columns, counting its own. */
function reach(
  { down: _tall, across: _wide, ...cell }: Looked,
  down: number,
  across: number,
): Looked {
  return { ...cell, ...(down > 1 ? { down } : {}), ...(across > 1 ? { across } : {}) };
}

/**
 * The rows with the cells that reach over a line made one line longer or shorter, for when that line
 * comes or goes. A cell whose own line goes moves into the next one it reaches over.
 */
function reached(rows: Rows, what: 'row' | 'column', index: number, by: 1 | -1): Rows {
  const next = rows.map((r) => [...r]);
  for (const { row, column, down, across, cell } of reaching(rows)) {
    const [from, long] = what === 'row' ? [row, down] : [column, across];
    const over =
      by > 0 ? index > from && index < from + long : index >= from && index < from + long;
    if (!over || (by < 0 && long < 2)) continue;
    const on = by < 0 && index === from ? 1 : 0;
    const [r, c] = what === 'row' ? [row + on, column] : [row, column + on];
    const there = next[r]?.[c];
    if (there === undefined) continue;
    const made = what === 'row' ? reach(cell, down + by, across) : reach(cell, down, across + by);
    // How a row looks is told on its first cell, and stays with the row.
    if (what === 'row' && on) {
      delete made.row;
      if (looked(there) && there.row) made.row = there.row;
    }
    next[r]![c] = made;
  }
  return next;
}

/** The rows with no words under a cell that reaches over them: such a cell is as large as one again. */
function uncovered(rows: Rows): Rows {
  const next = rows.map((r) => [...r]);
  for (const { row, column, down, across, cell } of reaching(rows)) {
    const under = rows
      .slice(row, row + down)
      .flatMap((r, i) => r.slice(column, column + across).filter((_, j) => i > 0 || j > 0));
    if (under.some((c) => textOfCell(c).trim() !== '')) next[row]![column] = reach(cell, 1, 1);
  }
  return next;
}

/** Rows whose columns change with `change`, each with the look of the whole row still on its first cell. */
function recolumned(rows: Rows, change: (row: unknown[]) => unknown[]): Rows {
  return rows.map((r) => {
    const look = looked(r[0]) ? r[0].row : undefined;
    if (!look) return change(r);
    const { row: _look, ...own } = r[0] as Looked;
    const [first, ...rest] = change([own, ...r.slice(1)]);
    if (first === undefined) return [];
    return [{ ...(looked(first) ? first : { text: textOfCell(first) }), row: look }, ...rest];
  });
}

/** A new empty row or column before `index`. */
export function added(e: Element, what: 'row' | 'column', index: number): Element {
  const rows = reached(rowsIn(e), what, index, 1);
  const blank = blankOf(e);
  // A new line of a table looks like the one before it, unless that is the header.
  const like = Math.max(index - 1, what === 'row' && e.header !== false ? 1 : 0);
  const made = (cell: unknown) => (e.type === 'chart' ? blank : blankLike(cell));
  if (what === 'row') {
    const width = rows[0]?.length ?? 1;
    const row = Array.from({ length: width }, (_, i) => made(rows[like]?.[i]));
    return withRows(e, rows.toSpliced(index, 0, row));
  }
  return withRows(
    e,
    recolumned(rows, (r) => r.toSpliced(index, 0, made(r[like] ?? r[index]))),
  );
}

/** The element without a row or a column. */
export function without(e: Element, what: 'row' | 'column', index: number): Element {
  const rows = reached(rowsIn(e), what, index, -1);
  if (what === 'row') return withRows(e, rows.toSpliced(index, 1));
  return withRows(
    e,
    recolumned(rows, (r) => r.toSpliced(index, 1)),
  );
}

/** Pasted text as cells, or null when it is words for one cell. */
export function pastedCells(e: Element, text: string, html: string): string[][] | null {
  const lines = e.type === 'chart' && /[\r\n]/.test(text.trim());
  const cells = text.includes('\t') || lines || /<table[\s>]/i.test(html);
  return cells ? rowsOf(text) : null;
}

/** Names for rows or columns that stay with them as others come, go or change around them. */
export interface Keyed {
  /** Each line's cells, as text to compare. */
  lines: string[][];
  keys: number[];
  next: number;
}

export const NO_KEYS: Keyed = { lines: [], keys: [], next: 0 };

/**
 * The names of `lines`, given what they were called. A line is known by its cells, or by its first
 * cell when the others changed, or else by its place when nothing there is known.
 */
export function keyed(lines: string[][], before: Keyed): Keyed {
  let { next } = before;
  const keys = Array<number | undefined>(lines.length).fill(undefined);
  const free = new Set(before.lines.keys());
  const take = (i: number, old: number) => {
    keys[i] = before.keys[old];
    free.delete(old);
  };
  const cells = (line: string[]) => JSON.stringify(line);
  // What is the same at either end was not touched, though a blank row looks like any other.
  const [now, was] = [lines.length, before.lines.length];
  const least = Math.min(now, was);
  const same = (i: number, old: number) => cells(lines[i]!) === cells(before.lines[old]!);
  let start = 0;
  while (start < least && same(start, start)) {
    take(start, start);
    start += 1;
  }
  for (let n = 1; n <= least - start && same(now - n, was - n); n++) take(now - n, was - n);
  const match = (about: (line: string[]) => string) => {
    lines.forEach((line, i) => {
      if (keys[i] !== undefined || about(line) === '') return;
      const like = [...free].filter((old) => about(before.lines[old]!) === about(line));
      if (like.length > 0) take(i, like.includes(i) ? i : like[0]!);
    });
  };
  match(cells);
  match((line) => line[0] ?? '');
  lines.forEach((_, i) => {
    if (keys[i] === undefined && free.has(i)) take(i, i);
  });
  return { lines, keys: keys.map((key) => key ?? next++), next };
}

/** What tells the rows and columns of a table apart. */
export interface TableNames {
  rows: Keyed;
  columns: Keyed;
}

/** The names of a table's rows and columns, given what they were called. */
export function namesOf(table: Element, was?: TableNames): TableNames {
  const cells = rowsIn(table).map((row) => row.map(textOfCell));
  const across = (cells[0] ?? []).map((_, i) => cells.map((row) => row[i]!));
  return {
    rows: keyed(cells, was?.rows ?? NO_KEYS),
    columns: keyed(across, was?.columns ?? NO_KEYS),
  };
}

/** Where a cell of a table is after others changed it; null when its row or column is not known. */
export function movedCell(cell: At, was: TableNames, now: TableNames): At | null {
  const place = (at: number, before: Keyed, after: Keyed) => {
    const to = after.keys.indexOf(before.keys[at]!);
    if (to < 0) return -1;
    const [old, line] = [before.lines[at]!, after.lines[to]!];
    // With lines come or gone, its place alone says nothing: something of it has to be the same.
    const named = old[0] !== '' && old[0] === line[0];
    const known = named || JSON.stringify(old) === JSON.stringify(line);
    return known || before.lines.length === after.lines.length ? to : -1;
  };
  const row = place(cell.row, was.rows, now.rows);
  const column = place(cell.column, was.columns, now.columns);
  return row < 0 || column < 0 ? null : { row, column };
}

import { useEffect, useRef, useState, type KeyboardEvent, type SyntheticEvent } from 'react';
import { Button, Checkbox, ContextMenu, formatKeys } from '@canvas/design';
import { offer } from './commands';
import type { Element } from './deck';
import {
  added,
  csvOf,
  keyed,
  least,
  NO_KEYS,
  pastedCells,
  reads,
  rowsIn,
  setCells,
  textOfCell,
  totalAt,
  withEnd,
  without,
  withTotal,
  type At,
  type Keyed,
  type Rows,
} from './datagrid';
import { same } from './edit';
import { typingStep, usePause, useUnsaved } from './pause';
import type { Sources } from './sources';

/** More rows than a slide can show; past them the numbers are better kept in a file. */
const MOST = 200;

/** One cell. What is typed is saved when the person pauses, leaves the cell or presses Enter. */
function Cell({
  value,
  label,
  heading,
  unread,
  readOnly,
  waits,
  onTake,
  onFocus,
  onKey,
  onPaste,
}: {
  value: string;
  label: string;
  heading: boolean;
  /** It should be a number and is not one. */
  unread: boolean;
  readOnly: boolean;
  /** Saves only when the person leaves it: half a name can be the name of another row. */
  waits: boolean;
  /** What has one `step` undoes together. Answers with what the cell says then. */
  onTake: (text: string, step: string) => string;
  onFocus: () => void;
  /** A key the cell has no use for itself. */
  onKey: (e: KeyboardEvent<HTMLTextAreaElement>) => void;
  /** Whether the grid took what was pasted; text for this cell alone comes back to put in. */
  onPaste: (text: string, html: string) => boolean | string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? value;
  /** It holds something typed that is not in the deck yet. */
  const [holds, setHolds] = useState(false);
  useUnsaved(holds);
  /**
   * What the cell said when the person began and when last saved, and the step that takes it back.
   * `sent` is what had been typed then: it doesn't go over what someone else wrote since.
   */
  const began = useRef({ value: '', kept: '', sent: '', step: '' });
  const keep = () => {
    if (readOnly) return;
    setHolds(false);
    if (draft === null || draft === began.current.sent) return;
    began.current.sent = draft;
    if (draft !== value) began.current.kept = onTake(draft, began.current.step);
  };
  usePause(waits ? null : draft, keep);
  // Words typed as the connection dropped stay in the cell until it is back.
  const take = () => {
    keep();
    if (!readOnly) setDraft(null);
  };
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!readOnly && document.activeElement !== field.current) take();
  }, [readOnly]);
  return (
    <textarea
      ref={field}
      className="dk-cell"
      rows={shown.split('\n').length}
      aria-label={label}
      aria-invalid={unread || undefined}
      data-heading={heading || undefined}
      data-draft={draft !== null || undefined}
      readOnly={readOnly}
      value={shown}
      onChange={(e) => {
        if (draft === null) began.current = { value, kept: value, sent: value, step: typingStep() };
        setDraft(e.target.value);
        setHolds(e.target.value !== value);
      }}
      onFocus={(e) => {
        e.currentTarget.select();
        onFocus();
      }}
      onBlur={take}
      onPaste={(e) => {
        const data = e.clipboardData;
        if (readOnly) return;
        const taken = onPaste(data.getData('text/plain'), data.getData('text/html'));
        if (taken === false) return;
        e.preventDefault();
        if (taken === true) {
          setDraft(null);
          setHolds(false);
        } else document.execCommand('insertText', false, taken);
      }}
      onKeyDown={(e) => {
        // The keys of an input method, such as Enter to take a word, are its own.
        if (e.nativeEvent.isComposing) return e.stopPropagation();
        const sideways = e.key === 'ArrowLeft' || e.key === 'ArrowRight';
        // While something is typed, these move among its letters and lines.
        if (draft !== null && (sideways || (e.key.startsWith('Arrow') && shown.includes('\n'))))
          return;
        if (e.key === 'Escape' && draft !== null) {
          e.stopPropagation();
          const { value: was, kept, step } = began.current;
          // What someone else wrote meanwhile stays.
          if (value !== was && value === kept) onTake(was, step);
          setDraft(null);
          setHolds(false);
        } else onKey(e);
      }}
    />
  );
}

/** The cells of the selected chart or table, below the slide. */
export function DataGrid({
  element,
  sources,
  editable,
  start,
  onChange,
  onDone,
}: {
  element: Element;
  sources: Sources;
  editable: boolean;
  /** The cell to begin in; a new object each time it is asked. */
  start?: At;
  /** What has one `step` undoes together. */
  onChange: (element: Element, step?: string) => void;
  onDone: () => void;
}) {
  const csv = csvOf(element);
  const [file, setFile] = useState<{ rows?: Rows; error?: string }>({});
  useEffect(() => {
    if (csv === undefined) return;
    let gone = false;
    setFile({});
    const read = async () => {
      const got = (await sources.read({ csvs: [csv], modules: [], pictures: [] })).rows[csv];
      if (gone) return;
      if (Array.isArray(got)) setFile({ rows: got as Rows });
      else setFile({ error: (got as { error?: string }).error });
    };
    void read();
    const stop = sources.subscribe(() => void read());
    return () => {
      gone = true;
      stop();
    };
  }, [csv, sources]);

  const table = useRef<HTMLTableElement>(null);
  /** The cell the person was last in, by the names of its row and column, and where it was. */
  const [at, setAt] = useState<At>({ row: 0, column: 0 });
  const last = useRef<At>({ row: 0, column: 0 });
  // The cell to go to once it is drawn, such as one of a row just added.
  const next = useRef<At | null>(null);
  const panel = useRef<HTMLElement>(null);
  const go = ({ row, column }: At): boolean => {
    const cell = table.current?.rows[row]?.cells[column]?.querySelector('textarea');
    cell?.focus();
    return !!cell;
  };
  const waiting = csv !== undefined && !file.rows && !file.error;
  useEffect(() => {
    if (!start) return;
    // A file's cells come a little later; until then the panel has the keys.
    next.current = start;
    panel.current?.focus();
  }, [start]);
  useEffect(() => {
    if (!next.current) return;
    const left = waiting && !panel.current?.contains(document.activeElement);
    if (left || go(next.current) || !waiting) next.current = null;
  });

  const held = csv === undefined ? rowsIn(element) : (file.rows ?? []);
  const rows = held.slice(0, MOST);
  const width = Math.max(0, ...rows.map((r) => r.length));
  const can = editable && csv === undefined;
  const few = least(element);
  const chart = element.type === 'chart';
  const heading = (row: number, column: number) =>
    chart ? row === 0 || column === 0 : row === 0 && element.header !== false;

  // A cell someone is typing in stays with its row and column as Claude changes the ones around it.
  const [rowNames, columnNames] = [useRef<Keyed>(NO_KEYS), useRef<Keyed>(NO_KEYS)];
  rowNames.current = keyed(
    rows.map((r) => r.map(textOfCell)),
    rowNames.current,
  );
  columnNames.current = keyed(
    Array.from({ length: width }, (_, i) => rows.map((r) => textOfCell(r[i]))),
    columnNames.current,
  );

  /** Where the cell the person was last in is now. */
  const now = (what: 'row' | 'column', names: Keyed, many: number) => {
    const index = names.keys.indexOf(at[what]);
    return index < 0 ? Math.min(last.current[what], many - 1) : index;
  };
  const here = {
    row: now('row', rowNames.current, rows.length),
    column: now('column', columnNames.current, width),
  };
  last.current = here;

  const key = (e: KeyboardEvent<HTMLTextAreaElement>, { row, column }: At) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    // Tab goes on past the last cell to a new row, unless that row is still empty: then it leaves.
    if (e.key === 'Tab' && !e.shiftKey && can && row === held.length - 1 && column === width - 1) {
      const kept = setCells(element, { row, column }, [[e.currentTarget.value]]);
      if (rowsIn(kept)[row]!.every((cell) => textOfCell(cell).trim() === '')) return;
      e.preventDefault();
      next.current = { row: row + 1, column: 0 };
      onChange(added(kept, 'row', row + 1));
      return;
    }
    const to = {
      ArrowUp: { row: row - 1, column },
      ArrowDown: { row: row + 1, column },
      ArrowLeft: { row, column: column - 1 },
      ArrowRight: { row, column: column + 1 },
      Enter: { row: row + 1, column },
    }[e.key];
    if (!to) return;
    // Shift extends the words picked, and gives a table's cell another line.
    if (e.shiftKey && (e.key !== 'Enter' || !chart)) return;
    e.preventDefault();
    if (rows[to.row] && to.column >= 0 && to.column < width) go(to);
    // From the last row, Enter still keeps what was typed.
    else if (e.key === 'Enter') {
      e.currentTarget.blur();
      go({ row, column });
    }
  };

  const add = (what: 'row' | 'column', by = 1) => {
    const index = here[what] + by;
    next.current = { ...here, [what]: index };
    onChange(added(element, what, index));
  };
  const remove = (what: 'row' | 'column') => {
    next.current = { ...here, [what]: Math.max(0, here[what] - 1) };
    onChange(without(element, what, here[what]));
  };

  // A chart's first row and column name the others.
  const fixed = { row: chart && here.row === 0, column: chart && here.column === 0 };
  const loses = {
    row: can && held.length > few.rows && !fixed.row,
    column: can && width > few.columns && !fixed.column,
  };
  /** Whether the row the person is in is a total of a waterfall. */
  const total = totalAt(element, here.row);
  /** The numbers that rows had before they became totals here, by the row and the names of all. */
  const had = useRef(new Map<string, unknown>());
  const rowKey = (row: number) =>
    JSON.stringify([element.id, row, held.map((r) => textOfCell(r[0]))]);
  useEffect(() => {
    // One that is no total any more has a number, and becomes a total anew.
    const totals = new Set(
      held
        .map((_, i) => i)
        .filter((i) => totalAt(element, i).on)
        .map(rowKey),
    );
    for (const key of had.current.keys()) if (!totals.has(key)) had.current.delete(key);
  }, [element.data, element.chart]);
  const turn = () => {
    const key = rowKey(here.row);
    if (!total.on) had.current.set(key, held[here.row]?.[1]);
    onChange(withTotal(element, here.row, !total.on, had.current.get(key)));
  };
  const [refused, setRefused] = useState(false);
  /** The cell that was pressed, as its menu opens. */
  const under = useRef<HTMLTextAreaElement | null>(null);
  const press = (e: SyntheticEvent) => {
    under.current = (e.target as HTMLElement).closest('td')?.querySelector('textarea') ?? null;
  };
  /** The cell the menu is about, and what was picked in it. */
  const about = useRef<{ cell: HTMLTextAreaElement; from: number; to: number } | null>(null);
  /** Paste into the cell as its key would. */
  const paste = async () => {
    const cell = document.activeElement;
    const clipboardData = new DataTransfer();
    try {
      for (const item of await navigator.clipboard.read())
        for (const type of ['text/plain', 'text/html'])
          if (item.types.includes(type))
            clipboardData.setData(type, await (await item.getType(type)).text());
    } catch {
      return setRefused(true);
    }
    setRefused(false);
    const text = clipboardData.getData('text/plain');
    if (!text || !(cell instanceof HTMLTextAreaElement) || cell !== document.activeElement) return;
    const pasted = new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true });
    if (cell.dispatchEvent(pasted)) document.execCommand('insertText', false, text);
  };
  const forCell = [
    [
      offer('cut', 'Cut', () => document.execCommand('cut'), can),
      offer('copy', 'Copy', () => document.execCommand('copy')),
      offer('paste', 'Paste', () => void paste(), can),
    ],
    [
      offer('row.above', 'Add row above', () => add('row', 0), can && !fixed.row),
      offer('row.below', 'Add row below', () => add('row'), can),
      offer('row.delete', 'Delete row', () => remove('row'), loses.row),
      ...(chart && element.chart === 'waterfall' && csv === undefined
        ? [
            {
              ...offer('row.total', 'This row is a total', turn, can && total.can),
              checked: total.on,
            },
          ]
        : []),
    ],
    [
      offer('column.before', 'Add column before', () => add('column', 0), can && !fixed.column),
      offer('column.after', 'Add column after', () => add('column'), can),
      offer('column.delete', 'Delete column', () => remove('column'), loses.column),
    ],
  ];

  return (
    <section
      ref={panel}
      className="dk-data"
      aria-label="Data"
      tabIndex={-1}
      onKeyDown={(e) => e.key === 'Escape' && !e.defaultPrevented && onDone()}
    >
      <header>
        <h2>{chart ? 'Chart data' : 'Table cells'}</h2>
        {csv === undefined ? (
          <div className="dk-data-actions">
            <Button size="sm" variant="ghost" disabled={!can} onClick={() => add('row')}>
              Add row
            </Button>
            <Button size="sm" variant="ghost" disabled={!can} onClick={() => add('column')}>
              Add column
            </Button>
            <Button size="sm" variant="ghost" disabled={!loses.row} onClick={() => remove('row')}>
              Delete row
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!loses.column}
              onClick={() => remove('column')}
            >
              Delete column
            </Button>
            {element.chart === 'waterfall' && (
              <Checkbox checked={total.on} disabled={!can || !total.can} onChange={turn}>
                This row is a total
              </Checkbox>
            )}
          </div>
        ) : (
          <div className="dk-data-actions">
            <span>
              From <code>{csv}</code>
            </span>
            <Button
              size="sm"
              variant="ghost"
              disabled={!editable || !file.rows || file.rows.length === 0}
              onClick={() => {
                next.current = { row: 0, column: 0 };
                // Read as if typed, so the numbers are numbers.
                const typed = file.rows!.map((r) => r.map(textOfCell));
                const empty = { ...element, data: { rows: [] } };
                onChange(setCells(empty, { row: 0, column: 0 }, typed));
              }}
            >
              Edit a copy here
            </Button>
          </div>
        )}
        <Button size="sm" variant="ghost" onClick={onDone}>
          Done
        </Button>
      </header>
      {csv !== undefined && file.error && <p className="dk-data-note">{file.error}</p>}
      {refused && (
        <p className="dk-data-note" role="status">
          {`The browser keeps the clipboard to itself here; press ${formatKeys('Mod-V').join('+')}.`}
        </p>
      )}
      <div className="dk-data-cells">
        <ContextMenu
          label="This cell"
          groups={forCell}
          disabled={false}
          onOpen={() => {
            const cell = under.current;
            if (!cell) return;
            if (cell !== document.activeElement) cell.focus();
            about.current = { cell, from: cell.selectionStart, to: cell.selectionEnd };
          }}
          onClosed={() => {
            const { cell, from, to } = about.current ?? {};
            cell?.focus();
            cell?.setSelectionRange(from!, to!);
          }}
        >
          <table ref={table} onPointerDownCapture={press} onContextMenuCapture={press}>
            <tbody>
              {rows.map((cells, row) => (
                <tr key={rowNames.current.keys[row]}>
                  {Array.from({ length: width }, (_, column) => {
                    const value = cells[column];
                    const name = row > 0 && heading(0, column) ? textOfCell(rows[0]![column]) : '';
                    return (
                      <td key={columnNames.current.keys[column]}>
                        <Cell
                          value={textOfCell(value)}
                          label={`Row ${row + 1}, column ${column + 1}${name && `, ${name}`}`}
                          heading={heading(row, column)}
                          unread={!reads(element, { row, column }, value)}
                          readOnly={!can}
                          waits={chart && heading(row, column)}
                          onTake={(text, step) => {
                            const next = setCells(element, { row, column }, [[text]]);
                            if (!same(next, element)) onChange(next, step);
                            return textOfCell(rowsIn(next)[row]?.[column]);
                          }}
                          onFocus={() =>
                            setAt({
                              row: rowNames.current.keys[row]!,
                              column: columnNames.current.keys[column]!,
                            })
                          }
                          onKey={(e) => key(e, { row, column })}
                          onPaste={(text, html) => {
                            const pasted = pastedCells(element, text, html);
                            if (!pasted) return false;
                            if (pasted.length === 1 && pasted[0]!.length === 1)
                              return pasted[0]![0]!;
                            onChange(withEnd(setCells(element, { row, column }, pasted)));
                            return true;
                          }}
                        />
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </ContextMenu>
      </div>
      {!reads(element, here, rows[here.row]?.[here.column]) && (
        <p className="dk-data-note" role="status">
          This is not a number, so the chart leaves it out.
        </p>
      )}
      {held.length > MOST && (
        <p className="dk-data-note">
          The first {MOST} of {held.length} rows are shown.
        </p>
      )}
    </section>
  );
}

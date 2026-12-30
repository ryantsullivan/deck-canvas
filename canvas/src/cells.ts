// Rows of cells as spreadsheets put them on the clipboard: tabs between cells, a line for each row,
// and quotes around a cell that holds a tab, a line break or a quote.

/** Rows as text a spreadsheet reads as cells. */
export function textOf(rows: string[][]): string {
  const cell = (text: string) =>
    /[\t\r\n"]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
  return rows.map((row) => row.map(cell).join('\t')).join('\n');
}

/**
 * The rows of some copied text, all as long as the longest; null when it is not a grid. Text with a
 * table in its HTML is one. So is text with the same number of cells in every row, unless it is a list,
 * which has a tab after each marker, or code, which starts with tabs.
 */
export function gridOf(text: string, html = ''): string[][] | null {
  if (!text.includes('\t')) return null;
  const rows = rowsOf(text);
  while (rows.length > 1 && rows.at(-1)!.every((c) => c === '')) rows.pop();
  const width = Math.max(...rows.map((r) => r.length));
  const list = rows.every((r) => /^(\W|o|\w{1,3}[.)])?$/.test(r[0]!));
  if (!/<table[\s>]/i.test(html) && (list || rows.some((r) => r.length !== width))) return null;
  return rows.map((r) => [...r, ...Array<string>(width - r.length).fill('')]);
}

/** The rows of text with tabs between cells, each as long as it is. */
export function rowsOf(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let at = 0;
  while (at <= text.length) {
    const quoted = /"((?:[^"]|"")*)"(?=[\t\r\n]|$)/y;
    quoted.lastIndex = at;
    const inQuotes = quoted.exec(text);
    const plain = /[^\t\r\n]*/y;
    plain.lastIndex = at;
    const cell = inQuotes ? inQuotes[1]!.replaceAll('""', '"') : plain.exec(text)![0];
    row.push(cell.trim());
    at = inQuotes ? quoted.lastIndex : plain.lastIndex;
    if (text[at] !== '\t') {
      rows.push(row);
      row = [];
      if (text.startsWith('\r\n', at)) at += 1;
    }
    at += 1;
  }
  // Copied rows end with a line break, which starts no row of its own.
  if (rows.length > 1 && /[\r\n]$/.test(text)) rows.pop();
  return rows;
}

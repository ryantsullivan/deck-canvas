import { expect, test, type Page } from '@playwright/test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { editSlide, readSlide } from './files';
import {
  added,
  asKind,
  totalAt,
  keyed,
  movedCell,
  namesOf,
  pastedCells,
  reads,
  setCells,
  valueOf,
  without,
} from '../src/datagrid';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

interface Element {
  id: string;
  type: string;
  [field: string]: unknown;
}

const elements = async (n: number) =>
  (
    await engine.tool<{ slide: { elements: Element[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements;
const element = async (n: number, id: string) => (await elements(n)).find((e) => e.id === id);

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

/** Choose a kind of chart by its picture. */
async function drawAs(page: Page, kind: string) {
  await page.getByRole('button', { name: /^Chart, / }).click();
  await page.getByRole('menuitem', { name: kind, exact: true }).click();
  await expect(page.getByRole('button', { name: `Chart, ${kind}` })).toBeVisible();
}

const grid = (page: Page) => page.getByRole('region', { name: 'Data', exact: true });
const cell = (page: Page, row: number, column: number) =>
  grid(page).getByRole('textbox', { name: new RegExp(`^Row ${row}, column ${column}\\b`) });

const paste = (page: Page, text: string, html = '') =>
  page.evaluate(
    ([text, html]) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData('text/plain', text!);
      if (html) clipboardData.setData('text/html', html);
      document.activeElement!.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
      );
    },
    [text, html],
  );

test('typed text is a number where a chart has one', () => {
  const chart = { id: 'c', type: 'chart' };
  const at = { row: 1, column: 1 };
  const read = (text: string) => valueOf(chart, at, text);
  expect(['1,200', ' $1,200.50 ', '62%', '(300)', '−4', '.5', '1e3', ''].map(read)).toEqual([
    1200,
    1200.5,
    62,
    -300,
    -4,
    0.5,
    1000,
    null,
  ]);
  // What could be read as another number stays as it was typed.
  expect(['about 5', '1,5', '12 15', '1,2000', '.', '-', 'E5', '1e999'].map(read)).toEqual(
    ['about 5', '1,5', '12 15', '1,2000', '.', '-', 'E5', '1e999'], // prettier-ignore
  );
  expect(reads(chart, at, '1,5')).toBe(false);
  expect(reads(chart, at, '1,500')).toBe(true);
  expect(valueOf(chart, { row: 1, column: 0 }, '2026')).toBe('2026');
  expect(valueOf({ id: 't', type: 'table' }, at, ' 5 ')).toBe(' 5 ');
});

test('pasted numbers that all carry one sign give the chart its units', () => {
  const chart = {
    id: 'c',
    type: 'chart',
    chart: 'column',
    data: {
      rows: [
        ['', 'A'],
        ['Q1', 1],
      ],
    },
  };
  const paste = (rows: string[][], e: Element = chart) => setCells(e, { row: 0, column: 0 }, rows);
  const money = paste([
    ['Quarter', 'Cost'],
    ['Q1', '$120'],
    ['Q2', '-$1,400'],
  ]);
  expect(money.units).toBe('$');
  expect((money.data as { rows: unknown[][] }).rows[2]).toEqual(['Q2', -1400]);
  expect(
    paste([
      ['', 'Share'],
      ['Q1', '62%'],
      ['Q2', '(3%)'],
    ]).units,
  ).toBe('%');
  // Not for one cell, or beside numbers that the chart has already, or when the sign is not known.
  expect(setCells(chart, { row: 1, column: 1 }, [['30%']]).units).toBeUndefined();
  const more = {
    ...chart,
    data: {
      rows: [
        ['', 'A'],
        ['Q1', 1],
        ['Q2', 2],
        ['Q3', 3],
      ],
    },
  };
  expect(setCells(more, { row: 1, column: 1 }, [['30%'], ['40%']]).units).toBeUndefined();
  const cited = {
    ...chart,
    data: {
      rows: [
        ['', 'A'],
        ['Q1', '{{fact:a}}'],
        ['Q2', '1,200'],
      ],
    },
  };
  expect(setCells(cited, { row: 1, column: 2 }, [['30%'], ['40%']]).units).toBeUndefined();
  expect(
    paste([
      ['', 'Cost'],
      ['Q1', 'HK$40'],
      ['Q2', 'HK$50'],
    ]).units,
  ).toBeUndefined();
  // Not when only some do, or when the chart has units already.
  expect(
    paste([
      ['', 'Cost'],
      ['Q1', '$120'],
      ['Q2', '80'],
    ]).units,
  ).toBeUndefined();
  expect(
    paste(
      [
        ['', 'Cost'],
        ['Q1', '$120'],
      ],
      { ...chart, units: '$k' },
    ).units,
  ).toBe('$k');
});

test('a highlight follows its category, and goes with it', () => {
  const data = { rows: [['Q', 'H'], ['Q1', 1], ['Q2', 2]] }; // prettier-ignore
  const chart = { id: 'c', type: 'chart', highlight: ['Q2'], data };
  const renamed = setCells(chart, { row: 2, column: 0 }, [['Second']]);
  expect(renamed.highlight).toEqual(['Second']);
  expect(without(renamed, 'row', 2)).not.toHaveProperty('highlight');
});

test('pasted text is cells where it was cells, blank ones included', () => {
  const [chart, table] = ['chart', 'table'].map((type) => ({ id: 'e', type }));
  expect(pastedCells(chart!, 'Q1\t5\r\n\t\r\n', '')).toEqual([['Q1', '5'], ['', '']]); // prettier-ignore
  expect(pastedCells(chart!, '5\r\n', '')).toBeNull();
  expect(pastedCells(table!, 'Hello\r\n', '<table>')).toEqual([['Hello']]);
  expect(pastedCells(table!, 'One\nTwo', '')).toBeNull();
  expect(valueOf(table!, { row: 0, column: 0 }, 'One\nTwo\n')).toBe('One\nTwo');
});

test('a row keeps its name as others come and go around it', () => {
  const rows = (text: string) => text.split(' ').map((row) => row.split('='));
  const first = keyed(rows('Q1=1 Q2=2 Q3=3'), { lines: [], keys: [], next: 0 });
  expect(first.keys).toEqual([0, 1, 2]);
  const after = (text: string) => keyed(rows(text), first).keys;
  expect(after('Q1=1 Q0=9 Q2=2 Q3=3')).toEqual([0, 3, 1, 2]);
  expect(after('Q2=2 Q3=3')).toEqual([1, 2]);
  expect(after('Q1=1 Q2=7 Q3=3')).toEqual([0, 1, 2]);
  expect(after('Q1=1 Second=2 Q3=3')).toEqual([0, 1, 2]);
  // Blank rows look alike, and each stays where it is.
  const blank = keyed(rows('A = = ='), { lines: [], keys: [], next: 0 });
  expect(keyed(rows('A B=1 = ='), blank).keys).toEqual([0, 1, 2, 3]);
  // One row added and another changed at once.
  expect(after('Q0=9 Q1=1 Q2=2 Q3=8')).toEqual([3, 0, 1, 2]);
});

test('a cell is found again after others change its table, or not at all', () => {
  const table = (...rows: string[][]) => namesOf({ id: 'e-t', type: 'table', rows });
  const was = table(['Team', 'Size'], ['Claims', '12'], ['Travel', '9']);
  const at = (now: string[][], cell = { row: 1, column: 1 }) =>
    movedCell(cell, was, namesOf({ id: 'e-t', type: 'table', rows: now }, was));
  // A row above, or a column before.
  const [head, claims, travel] = [
    ['Team', 'Size'],
    ['Claims', '12'],
    ['Travel', '9'],
  ];
  expect(at([head!, ['Intake', '7'], claims!, travel!])).toEqual({ row: 2, column: 1 });
  const wider = [
    ['Team', 'Lead', 'Size'],
    ['Claims', 'Ada', '12'],
    ['Travel', 'Bo', '9'],
  ];
  expect(at(wider)).toEqual({ row: 1, column: 2 });
  // Other words in the same place are the same cell, as long as no line came or went.
  expect(at([head!, ['Claims team', '14'], travel!])).toEqual({ row: 1, column: 1 });
  expect(at([head!, ['Intake', '7'], ['Claims team', '14'], travel!])).toBeNull();
  // Gone with its row, or its column.
  expect(at([head!, travel!])).toBeNull();
  expect(at([['Team'], ['Claims'], ['Travel']])).toBeNull();
});

test('words being typed stay with their row as Claude adds one above', async ({ page }) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await open(page, 3);
  await page.locator('.dk-stage g[data-id="e-chart"]').first().dblclick({ force: true });
  await cell(page, 3, 2).focus();
  await page.keyboard.type('900');
  const { rows } = (await element(3, 'e-chart'))!.data as { rows: unknown[][] };
  await engine.tool('set_data', {
    path: 'sample.deck',
    slide: 3,
    element: 'e-chart',
    rows: rows.toSpliced(1, 0, ['Q0', 100]),
  });
  await expect(cell(page, 4, 2)).toBeFocused();
  await page.keyboard.press('Enter');
  // The buttons are about the row the person is in, wherever it went.
  await engine.tool('set_data', {
    path: 'sample.deck',
    slide: 3,
    element: 'e-chart',
    rows: rows.toSpliced(1, 0, ['Q0', 100]).with(3, ['Q2', 900]).toSpliced(1, 0, ['Q', 1]),
  });
  await expect(cell(page, 6, 1)).toHaveValue('Q3');
  await grid(page).getByRole('button', { name: 'Delete row' }).click();
  await expect
    .poll(async () => ((await element(3, 'e-chart'))!.data as { rows: unknown[][] }).rows)
    .toEqual([rows[0], ['Q', 1], ['Q0', 100], rows[1], ['Q2', 900], rows[4]]);
});

test("a chart's cells are typed, pasted and undone, and the chart follows", async ({ page }) => {
  await open(page, 3);
  await page.locator('.dk-stage g[data-id="e-chart"]').first().dblclick({ force: true });
  await expect(cell(page, 1, 1)).toBeFocused();
  await expect(cell(page, 5, 2)).toHaveValue('1900');
  await expect(cell(page, 5, 2)).toHaveAccessibleName('Row 5, column 2, Hours');

  // The arrows go from cell to cell; Enter keeps what was typed and goes down.
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowDown');
  await expect(cell(page, 2, 2)).toBeFocused();
  await page.keyboard.type('1,250');
  await page.keyboard.press('Enter');
  await expect(cell(page, 3, 2)).toBeFocused();
  const rows = async () => ((await element(3, 'e-chart'))?.data as { rows: unknown[][] }).rows;
  await expect.poll(async () => (await rows())[1]).toEqual(['Q1', 1250]);
  await expect(page.locator('.dk-stage g[data-id="e-chart"]').first()).toContainText('1,250');

  // Undo from a cell is the deck's; Escape gives up what was typed, and then leaves the cells.
  await page.keyboard.press('Control+z');
  await expect(cell(page, 2, 2)).toHaveValue('300');
  await page.keyboard.type('7');
  await page.keyboard.press('Escape');
  await expect(cell(page, 3, 2)).toHaveValue('850');

  // Cells pasted from a spreadsheet spread out from here, with new rows and columns.
  await cell(page, 5, 1).focus();
  await paste(page, 'Q4\t2,000\t10%\r\nQ5\t2,100\tsoon\r\n');
  await expect(cell(page, 6, 1)).toHaveValue('Q5');
  await expect
    .poll(async () => (await rows()).slice(4))
    .toEqual([
      ['Q4', 2000, 10],
      ['Q5', 2100, 'soon'],
    ]);
  await expect(cell(page, 6, 3)).toHaveAttribute('aria-invalid', 'true');
  await expect(cell(page, 2, 3)).toHaveValue('');

  // Rows and columns come and go beside the cell the person is in.
  await cell(page, 6, 3).focus();
  await grid(page).getByRole('button', { name: 'Delete column' }).click();
  await expect(cell(page, 6, 2)).toBeFocused();
  await grid(page).getByRole('button', { name: 'Delete row' }).click();
  await expect(cell(page, 5, 2)).toBeFocused();
  await grid(page).getByRole('button', { name: 'Add row' }).click();
  await expect(cell(page, 6, 2)).toBeFocused();
  await expect.poll(async () => (await rows()).length).toBe(6);
  await cell(page, 1, 1).focus();
  await expect(grid(page).getByRole('button', { name: 'Delete row' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(grid(page)).toHaveCount(0);
  await expect(page.locator('.dk-catch')).toBeFocused();

  // What the chart draws and says is set beside it.
  const panel = page.getByRole('region', { name: 'Properties' });
  await drawAs(page, 'Bars');
  await panel.getByRole('combobox', { name: 'Pick out' }).selectOption('Q2');
  await panel.getByRole('textbox', { name: 'Source' }).fill('');
  await panel.getByRole('textbox', { name: 'Units' }).fill('hours a week');
  await panel.getByRole('textbox', { name: 'Title' }).fill('Hours freed, 2027');
  await page.keyboard.press('Enter');
  await expect
    .poll(() => element(3, 'e-chart'))
    .toMatchObject({
      chart: 'bar',
      highlight: ['Q2'],
      units: 'hours a week',
      exhibit: 'Hours freed, 2027',
    });
  await expect(page.locator('.dk-stage .dk-slide svg')).toContainText('(hours a week)');
  expect(await element(3, 'e-chart')).not.toHaveProperty('source');
});

test('a waterfall adds up to a total the person does not type', async ({ page }) => {
  await open(page, 3);
  await page.locator('.dk-stage g[data-id="e-chart"]').first().dblclick({ force: true });
  await drawAs(page, 'Waterfall');
  await cell(page, 5, 2).fill('total');
  await page.keyboard.press('Enter');
  await expect(cell(page, 5, 2)).not.toHaveAttribute('aria-invalid', 'true');
  const chart = page.locator('.dk-stage g[data-id="e-chart"]').first();
  await expect(chart).toContainText('+850');
  await expect(chart).toContainText('2,550');
});

test('a chart turned into a scatter asks for the numbers it needs', async ({ page }) => {
  await open(page, 3);
  const chart = page.locator('.dk-stage g[data-id="e-chart"]').first();
  await chart.click({ force: true });
  const panel = page.getByRole('region', { name: 'Properties' });
  await drawAs(page, 'Scatter');
  await expect(cell(page, 1, 3)).toHaveValue('Up');
  await expect(chart).toContainText('no row has a number in every column yet');
  await cell(page, 2, 3).fill('4');
  await page.keyboard.press('Enter');
  await cell(page, 3, 3).fill('9');
  await page.keyboard.press('Enter');
  await expect(chart.locator('circle')).toHaveCount(2);
  await expect(chart).toContainText('Q2');
});

test('the cells of a table are edited in rows, and a new chart opens its own', async ({ page }) => {
  await open(page, 5);
  const before = await elements(5);
  const added = async () => (await elements(5)).filter((e) => !before.some((b) => b.id === e.id));
  await page.keyboard.press('Alt+Shift+t');
  await expect(page.locator('.dk-typing')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Alt+e');
  await expect(cell(page, 1, 1)).toBeFocused();
  await page.keyboard.type('Queue');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('or team');
  await page.keyboard.press('Tab');
  await expect(cell(page, 1, 2)).toBeFocused();
  const rows = async () => (await added())[0]?.rows as string[][];
  await expect.poll(async () => (await rows())[0]).toEqual(['Queue\nor team', '', '']);
  // Lines are words of one cell, unless they were cells.
  await paste(page, 'New\nOld');
  await cell(page, 3, 1).focus();
  await paste(page, 'New\nOld', '<table><tr><td>New</td></tr><tr><td>Old</td></tr></table>');
  await expect
    .poll(async () => (await rows()).map((r) => r[0]))
    .toEqual(['Queue\nor team', '', 'New', 'Old']);

  // Tab goes on past the last cell to a new row, and out of the cells from an empty one.
  await cell(page, 4, 3).focus();
  await page.keyboard.type('Last');
  await page.keyboard.press('Tab');
  await expect(cell(page, 5, 1)).toBeFocused();
  await expect.poll(async () => (await rows())[3]![2]).toBe('Last');
  await cell(page, 5, 3).focus();
  await page.keyboard.press('Tab');
  await expect(grid(page).locator(':focus')).toHaveCount(0);
  expect((await rows()).length).toBe(5);
  await cell(page, 5, 1).focus();
  await grid(page).getByRole('button', { name: 'Delete row' }).click();
  await expect(cell(page, 5, 1)).toHaveCount(0);

  await page.keyboard.press('Escape');
  await page.keyboard.press('Alt+c');
  await expect(cell(page, 1, 1)).toBeFocused();
  await expect(grid(page).getByRole('heading')).toHaveText('Chart data');
  await expect.poll(async () => (await added()).map((e) => e.type)).toEqual(['table', 'chart']);
});

test('the words of a table are typed in its cells', async ({ page }) => {
  await open(page, 5);
  const before = await elements(5);
  const table = async () => (await elements(5)).find((e) => !before.some((b) => b.id === e.id));
  const rows = async () => (await table())?.rows as string[][] | undefined;
  const field = page.locator('.dk-typing');
  await page.keyboard.press('Alt+Shift+t');
  await expect(field).toBeFocused();
  // Tab goes along the row, Enter is another line, and what is typed at once is kept.
  await page.keyboard.type('Queue');
  await page.keyboard.press('Enter');
  await page.keyboard.type('or team');
  await page.keyboard.press('Tab');
  await page.keyboard.type('Days');
  await expect(field).toHaveCSS('font-weight', '700');
  await expect.poll(async () => (await rows())?.[0]).toEqual(['Queue\nor team', 'Days', '']);
  await expect(grid(page)).toHaveCount(0);

  // A press on another cell goes on there, and a double-click opens the one under it.
  const box = (await page.locator('.dk-selection').boundingBox())!;
  const last = [box.x + box.width - 14, box.y + box.height - 14] as const;
  await page.mouse.click(...last);
  await expect(field).toBeFocused();
  await expect(field).toHaveText('');
  await page.keyboard.type('Last');
  // Past the last cell is a new row, with what is typed before it is drawn.
  await page.keyboard.press('Tab');
  await page.keyboard.type('More');
  await expect
    .poll(async () => (await rows())?.map((r) => r.join('|')))
    .toEqual(['Queue\nor team|Days|', '||', '||', '||Last', 'More||']);
  await page.keyboard.press('Shift+Tab');
  await expect(field).toHaveText('Last');
  await page.keyboard.press('Escape');
  await expect(field).toHaveCount(0);
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  // One undo takes back a cell at a time; the words of the others stay.
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await rows())?.at(-1)?.[0]).toBe('');

  // Cells from a spreadsheet fill the ones from here on.
  await page.locator('.dk-stage text', { hasText: 'Days' }).dblclick({ force: true });
  await expect(field).toHaveText('Days');
  await paste(page, 'Hours\tCost\n12\t$40', '<table><tr><td>Hours</td></tr></table>');
  await expect
    .poll(async () => (await rows())?.slice(0, 2))
    .toEqual([
      ['Queue\nor team', 'Hours', 'Cost'],
      ['', '12', '$40'],
    ]);

  // From the keyboard, Enter opens the first cell with its words picked.
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(field).toContainText('Queue');
  await page.keyboard.type('Team');
  await page.keyboard.press('Escape');
  await expect.poll(async () => (await rows())?.[0]?.[0]).toBe('Team');
});

test('words typed in a table stay with their row as Claude adds one above', async ({ page }) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 5,
    set: [
      {
        id: 'e-table',
        type: 'table',
        box: { x: 1, y: 4, w: 6, h: 2 },
        rows: [
          ['Team', 'Size'],
          ['Claims', '12'],
        ],
      },
    ],
  });
  await open(page, 5);
  await page
    .locator('.dk-stage g[data-id="e-table"] text', { hasText: /^12$/ })
    .dblclick({ force: true });
  await page.keyboard.press('End');
  await page.keyboard.type('0');
  const rows = [
    ['Team', 'Size'],
    ['Intake', '7'],
    ['Claims', '12'],
  ];
  const now = (await element(5, 'e-table'))!;
  await engine.tool('edit_slide', { path: 'sample.deck', slide: 5, set: [{ ...now, rows }] });
  await expect(page.locator('.dk-stage g[data-id="e-table"]')).toContainText('Intake');
  await page.keyboard.type('5');
  await page.keyboard.press('Escape');
  await expect
    .poll(async () => (await element(5, 'e-table'))?.rows)
    .toEqual([rows[0], rows[1], ['Claims', '1205']]);
});

test('words typed in a cell while the canvas is away go to that cell', async ({ page }) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  const rows = [
    ['Team', 'Size'],
    ['Claims', '12'],
  ];
  const table = { id: 'e-table', type: 'table', box: { x: 1, y: 4, w: 6, h: 2 }, rows };
  const opened = await engine.tool<{ slides: { id: string }[] }>('open_deck', {
    path: 'sample.deck',
  });
  await engine.tool('edit_slide', { path: 'sample.deck', slide: 5, set: [table] });
  await open(page, 5);
  await expect.poll(() => readSlide(engine.root, opened.slides[4]!.id)).toContain('Claims');
  await page
    .locator('.dk-stage g[data-id="e-table"] text', { hasText: /^12$/ })
    .dblclick({ force: true });
  engine.crash();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await page.keyboard.press('End');
  await page.keyboard.type('0');
  // Cells pasted meanwhile are not lost either: they stay with the words of this one.
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.setData('text/plain', '1\t2');
    document.activeElement!.dispatchEvent(
      new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }),
    );
  });
  await page.keyboard.press('Escape');
  // A row comes in above before the canvas is back.
  editSlide(engine.root, opened.slides[4]!.id, (html) =>
    html.replace(/(?=<tr>\s*<td>Claims)/, '<tr><td>Intake</td><td>7</td></tr>\n'),
  );
  engine = await Engine.in(engine.root);
  await expect
    .poll(async () => JSON.stringify((await element(5, 'e-table'))?.rows), { timeout: 15_000 })
    .toMatch(/\["Intake","7"\],\["Claims","1201\D+2"\]/);
});

test('a table makes room at once for words that outgrow their cell', async ({ page }) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 5,
    set: [
      {
        id: 'e-table',
        type: 'table',
        box: { x: 1, y: 4, w: 6, h: 2 },
        rows: [
          ['Team', 'Size'],
          ['Claims', '12'],
          ['Intake', '7'],
        ],
      },
    ],
  });
  await open(page, 5);
  await page
    .locator('.dk-stage g[data-id="e-table"] text', { hasText: /^Claims$/ })
    .dblclick({ force: true });
  await page.keyboard.press('End');
  // Every key comes well before the pause that hands the words on.
  for (const word of ' who look at each new claim, and call back about what is missing'.split(
    ' ',
  )) {
    await page.keyboard.type(`${word} `, { delay: 20 });
    await page.evaluate(() => new Promise((r) => setTimeout(r, 150)));
    const over = await page
      .locator('.dk-typing')
      .evaluate((el) => (el as HTMLElement).offsetHeight - el.parentElement!.clientHeight);
    expect(over, `after "${word}"`).toBeLessThan(3);
  }
});

test('the cells go when something else is selected, another chart too', async ({ page }) => {
  await open(page, 4);
  await page.locator('.dk-stage g[data-id="e-volume"]').first().dblclick({ force: true });
  await expect(cell(page, 2, 1)).toHaveValue('Simple');
  await page.locator('.dk-stage g[data-id="e-effort"]').first().click({ force: true });
  await expect(grid(page)).toHaveCount(0);
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-effort');
});

test('a chart that reads a file shows it, and can take a copy', async ({ page }) => {
  mkdirSync(join(engine.root, 'sample.deck/data'));
  writeFileSync(
    join(engine.root, 'sample.deck/data/hours.csv'),
    'Quarter,Hours\nQ1,"1,200"\nQ2,\n',
  );
  editSlide(engine.root, 's-hours', (html) =>
    html.replace(/(<chart [^>]*)>[^<]*</, '$1 data="data/hours.csv"><'),
  );
  await open(page, 3);
  await page.locator('.dk-stage g[data-id="e-chart"]').first().click({ force: true });
  await page.keyboard.press('Alt+e');
  await expect(grid(page)).toContainText('data/hours.csv');
  await expect(cell(page, 1, 1)).toBeFocused();
  await expect(cell(page, 2, 2)).toHaveValue('1,200');
  await expect(cell(page, 2, 2)).not.toBeEditable();
  await grid(page).getByRole('button', { name: 'Edit a copy here' }).click();
  await expect(cell(page, 1, 1)).toBeFocused();
  await expect
    .poll(async () => (await element(3, 'e-chart'))?.data)
    .toEqual({ rows: [['Quarter', 'Hours'], ['Q1', 1200], ['Q2', null]] }); // prettier-ignore
});

test('a chart takes an order, a target line and a growth arrow', async ({ page }) => {
  await open(page, 3);
  const chart = page.locator('.dk-stage g[data-id="e-chart"]').first();
  await chart.click({ force: true });
  const panel = page.getByRole('region', { name: 'Properties' });
  await drawAs(page, 'Columns');
  await panel.getByRole('combobox', { name: 'Sort' }).selectOption('Largest first');
  const target = panel.getByRole('textbox', { name: 'Target', exact: true });
  await target.fill('soon');
  await target.press('Enter');
  await expect(target).toHaveValue('');
  await target.fill('1,500');
  await target.press('Enter');
  await expect(chart).toContainText('1,500');
  const name = panel.getByRole('textbox', { name: 'Target name' });
  await name.fill('Plan');
  await name.press('Enter');
  await expect(chart).toContainText('Plan');
  await panel.getByRole('combobox', { name: 'Growth' }).selectOption('Q1');
  await panel.getByRole('combobox', { name: 'Until' }).selectOption('Q2');
  await expect(chart).toContainText('%');
  await expect
    .poll(() => element(3, 'e-chart'))
    .toMatchObject({
      sort: 'descending',
      targets: [{ value: 1500, label: 'Plan' }],
      growth: [{ from: 'Q1', to: 'Q2' }],
    });
  // The arrow follows a category to its new name.
  await chart.dblclick({ force: true });
  await cell(page, 3, 1).fill('Spring');
  await page.keyboard.press('Enter');
  await expect
    .poll(() => element(3, 'e-chart'))
    .toMatchObject({ growth: [{ from: 'Q1', to: 'Spring' }] });
  // Its text names no series while there is only one.
  await expect(chart).not.toContainText('Hours +');
});

test('a line beside columns of another size has a scale and units of its own', async ({ page }) => {
  await open(page, 3);
  const chart = page.locator('.dk-stage g[data-id="e-chart"]').first();
  await chart.click({ force: true });
  const panel = page.getByRole('region', { name: 'Properties' });
  await page.getByRole('button', { name: /^Chart, / }).click();
  const kinds = page.getByRole('menuitem');
  await expect(kinds).toHaveCount(15);
  // Every one is in sight.
  for (const kind of await kinds.all()) await expect(kind).toBeInViewport({ ratio: 1 });
  await page.getByRole('menuitem', { name: 'Columns and a line' }).click();
  await expect(panel.getByRole('combobox', { name: 'Line scale' })).toHaveValue('');
  await panel.getByRole('textbox', { name: 'Line units' }).fill('%');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await element(3, 'e-chart'))?.lineUnits).toBe('%');
  await panel.getByRole('combobox', { name: 'Line scale' }).selectOption('The same as the columns');
  await expect.poll(async () => (await element(3, 'e-chart'))?.secondScale).toBe(false);
});

test('a waterfall made of typed numbers ends in a total, and any row can be one', async ({
  page,
}) => {
  await open(page, 3);
  const chart = page.locator('.dk-stage g[data-id="e-chart"]').first();
  await chart.dblclick({ force: true });
  await cell(page, 1, 1).focus();
  await paste(page, 'Step\tCost\nPlan\t4.2\nPrice\t0.6\nVolume\t-0.3\nMix\t0.1\nResult\t4.6');
  await drawAs(page, 'Waterfall');
  await expect(cell(page, 6, 2)).toHaveValue('total');
  await expect(chart).toContainText('4.6');
  await expect(chart).not.toContainText('+4.6');
  const total = page.getByRole('checkbox', { name: 'This row is a total' });
  await cell(page, 1, 1).focus();
  await expect(total).toBeDisabled();
  await cell(page, 4, 2).focus();
  await expect(total).not.toBeChecked();
  await total.click();
  await expect(cell(page, 4, 2)).toHaveValue('total');
  await expect(total).toBeChecked();
  await cell(page, 4, 2).click({ button: 'right' });
  await page.getByRole('menuitemcheckbox', { name: 'This row is a total' }).click();
  await expect(cell(page, 4, 2)).toHaveValue('-0.3');
  // The number it had is that of now, not of the first time.
  await cell(page, 4, 2).fill('0.5');
  await page.keyboard.press('Tab');
  await cell(page, 4, 2).fill('total');
  await page.keyboard.press('Tab');
  await cell(page, 4, 2).focus();
  await expect(total).toBeChecked();
  await total.click();
  await expect(cell(page, 4, 2)).toHaveValue('4.8');
  await cell(page, 4, 2).fill('-0.3');
  await page.keyboard.press('Tab');
  // As columns it has the numbers again.
  await drawAs(page, 'Columns');
  await expect(cell(page, 6, 2)).toHaveValue('4.6');
});

test('totals of a waterfall become the numbers they stand for', () => {
  const chart = (rows: unknown[][]): Element =>
    ({ id: 'c', type: 'chart', chart: 'waterfall', data: { rows } }) as unknown as Element;
  const values = (e: Element, kind: string) => {
    const { data } = asKind(e, kind) as { data?: { rows: unknown[][] } };
    return data?.rows.slice(1).map((r) => r[1]);
  };
  const two = [
    ['', 'A'],
    ['Start', 10],
    ['Half', 'total'],
    ['More', '1,005'],
    ['End', 'total'],
  ];
  expect(values(chart(two), 'column')).toEqual([10, 10, '1,005', 1015]);
  expect(values(chart(two), 'scatter')).toEqual([10, 10, '1,005', 1015]);
  // What a cited number is, is not known here, so nothing is lost.
  const cited = [
    ['', 'A'],
    ['Start', '{{fact:a}}'],
    ['More', 5],
    ['End', 'total'],
  ];
  expect(values(chart(cited), 'column')).toEqual(['{{fact:a}}', 5, 'total']);
  expect(totalAt(chart(cited), 3)).toEqual({ on: true, can: false });
  const spaced = [
    ['', 'A'],
    ['Start', 10],
    ['More', '1 005'],
    ['End', 'total'],
  ];
  expect(values(chart(spaced), 'column')).toEqual([10, '1 005', 'total']);
  // A result is a total only when it is what the rows before it come to.
  const plain = {
    ...chart([
      ['', 'A'],
      ['a', 1],
      ['b', 2],
      ['c', 3],
      ['d', 7],
    ]),
    chart: 'column',
  };
  expect(values(plain as Element, 'waterfall')).toBeUndefined();
});

test('cells that reach over others keep the words around them as lines come and go', () => {
  const tall = { text: 'Claims', down: 2 };
  const wide = { text: 'Year', across: 2 };
  const table = {
    id: 't',
    type: 'table',
    rows: [
      ['', wide, ''],
      [tall, '1', '2'],
      ['', '3', '4'],
      ['Policy', '5', '6'],
    ],
  };
  const rows = (e: object) => (e as { rows: unknown[][] }).rows;
  // The line below what is merged leaves with it one shorter, and nothing else is covered.
  expect(rows(without(table, 'row', 2)).map((r) => r[0])).toEqual([
    '',
    { text: 'Claims' },
    'Policy',
  ]);
  // The merged cell's own line goes: its words go on to the next.
  expect(rows(without(table, 'row', 1))[1]).toEqual([{ text: 'Claims' }, '3', '4']);
  expect(rows(without(table, 'column', 1))[0]).toEqual(['', { text: 'Year' }]);
  // A line inside makes it longer, one beside does not.
  expect(rows(added(table, 'row', 2))[1]![0]).toEqual({ text: 'Claims', down: 3 });
  expect(rows(added(table, 'row', 3))[1]![0]).toEqual(tall);
  expect(rows(added(table, 'column', 2))[0]![1]).toEqual({ text: 'Year', across: 3 });
  // How a whole row looks stays with the row, whichever column is its first.
  const late = {
    ...table,
    rows: [
      [{ text: 'Rent', row: { class: 'late' } }, '1'],
      ['Pay', '2'],
    ],
  };
  expect(rows(without(late, 'column', 0))).toEqual([
    [{ text: '1', row: { class: 'late' } }],
    ['2'],
  ]);
  expect(rows(added(late, 'column', 1))[0]).toEqual([
    { text: 'Rent', row: { class: 'late' } },
    { text: '' },
    '1',
  ]);
  // Words put where a merged cell reaches part the cells again, so they are seen.
  expect(rows(setCells(table, { row: 2, column: 0 }, [['Appeals']])).map((r) => r[0])).toEqual([
    '',
    { text: 'Claims' },
    'Appeals',
    'Policy',
  ]);
});

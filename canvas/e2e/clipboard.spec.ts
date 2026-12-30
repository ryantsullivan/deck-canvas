import { expect, test, type Page } from '@playwright/test';
import { cpSync, existsSync, writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import * as Y from 'yjs';
import { gridOf, textOf } from '../src/cells';
import { pasteElements, repeated } from '../src/clipboard';
import { placed } from '../src/edit';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

interface Element {
  id: string;
  type: string;
  zone?: string;
  box?: { x: number; y: number; w: number; h: number };
  [field: string]: unknown;
}

const elements = async (slide: number, path = 'sample.deck') =>
  (await engine.tool<{ slide: { elements: Element[] } }>('read_slide', { path, slide })).slide
    .elements;

async function open(page: Page, n: number, path = 'sample.deck') {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

const press = (page: Page, id: string, modifiers: 'Shift'[] = []) =>
  page.locator(`.dk-stage g[data-id="${id}"]`).first().click({ force: true, modifiers });

/** The middle of a drawn line, on the stage. */
async function middleOf(page: Page, id: string) {
  const line = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
  const stage = (await page.locator('.dk-overlay').boundingBox())!;
  return { x: line.x + line.width / 2 - stage.x, y: line.y + line.height / 2 - stage.y };
}

test('cells from a spreadsheet read as rows', () => {
  expect(gridOf('one line')).toBeNull();
  expect(gridOf('a\tb\r\n1\t2\r\n')).toEqual([
    ['a', 'b'],
    ['1', '2'],
  ]);
  expect(gridOf('"two\nlines"\t"say ""hi"""\n5" pipe\t')).toEqual([
    ['two\nlines', 'say "hi"'],
    ['5" pipe', ''],
  ]);
  expect(gridOf('a\tb\tc\nd', '<table>')).toEqual([
    ['a', 'b', 'c'],
    ['d', '', ''],
  ]);
  // Not a list, code, or a line with a tab in it somewhere.
  expect(gridOf('•\tFirst point\n•\tSecond point')).toBeNull();
  expect(gridOf('1.\tFirst\n2.\tSecond')).toBeNull();
  expect(gridOf('\tif (a)\n\treturn')).toBeNull();
  expect(gridOf('Name:\tPat\nplain words')).toBeNull();
  const rows = [
    ['two\nlines', 'a "b"'],
    ['1', ''],
  ];
  expect(gridOf(textOf(rows))).toEqual(rows);
});

test('elements are copied, cut and duplicated within a deck', async ({ page }) => {
  await open(page, 5);
  const before = await elements(5);
  const added = async () => (await elements(5)).filter((e) => !before.some((b) => b.id === e.id));

  // Two shapes and the line between them stay joined to each other.
  await press(page, 'e-a');
  await press(page, 'e-b', ['Shift']);
  await expect(page.locator('.dk-selection')).toHaveCount(2);
  await page.keyboard.press('Alt+l');
  await expect.poll(async () => (await added()).length).toBe(1);
  const line = (await added())[0]!.id;
  // The new line is selected; the shapes join it.
  await expect(page.locator(`.dk-selection[data-element="${line}"]`)).toBeVisible();
  await press(page, 'e-a', ['Shift']);
  await press(page, 'e-b', ['Shift']);
  await expect(page.locator('.dk-selection')).toHaveCount(3);
  await page.keyboard.press('Control+c');
  await page.keyboard.press('Control+v');
  await expect.poll(async () => (await added()).length).toBe(4);
  const [, ...copies] = await added();
  const [a, b, joined] = [copies[0]!, copies[1]!, copies[2]!];
  const from = before.find((e) => e.id === 'e-a')!;
  expect(a).toMatchObject({ text: from.text, shape: from.shape });
  expect(a.box).toMatchObject({ x: from.box!.x + 0.25, y: from.box!.y + 0.25 });
  expect(joined).toMatchObject({ from: { element: a.id }, to: { element: b.id } });
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await added()).length).toBe(1);

  await page.keyboard.press('Control+a');
  await expect(page.locator('.dk-selection')).toHaveCount(before.length + 1);
  await press(page, 'e-c');
  await page.keyboard.press('Control+d');
  await expect.poll(async () => (await added()).length).toBe(2);

  // Its copy covers it, so that goes first.
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await added()).length).toBe(1);

  // Cut from one slide, and back on another.
  await press(page, 'e-c');
  await page.keyboard.press('Control+x');
  await expect.poll(async () => (await elements(5)).some((e) => e.id === 'e-c')).toBe(false);
  await page.keyboard.press('PageDown');
  await expect(page.locator('.dk-stage .dk-slide')).toHaveAttribute('data-slide', 's-flow');
  await page.keyboard.press('Control+v');
  await expect
    .poll(async () => (await elements(6)).at(-1))
    .toMatchObject({ type: 'shape', shape: 'chevron', box: { x: 8.2, y: 2.6 } });
});

test('slides and their files go from one deck to another', async ({ page, context }) => {
  // The other deck has a file of the same name with other numbers in it.
  cpSync(join(engine.root, 'sample.deck'), join(engine.root, 'other.deck'), { recursive: true });
  for (const [deck, hours] of [
    ['sample', 900],
    ['other', 1],
  ] as const) {
    mkdirSync(join(engine.root, `${deck}.deck/data`), { recursive: true });
    writeFileSync(
      join(engine.root, `${deck}.deck/data/hours.csv`),
      `Quarter,Hours\nQ1,${hours}\nQ2,2\n`,
    );
  }
  // And a fact under the same key.
  for (const [deck, value] of [
    ['sample', 1900],
    ['other', 1],
  ] as const)
    writeFileSync(
      join(engine.root, `${deck}.deck/facts.json`),
      JSON.stringify({
        saved: { value, unit: 'hours' },
        ...(deck === 'other' ? { all_hours: 7 } : {}),
      }),
    );
  await open(page, 3);
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 3,
    set: [
      {
        id: 'e-title',
        zone: 'title',
        type: 'text',
        text: 'Frees {{fact:saved}} of {{fact:all_hours}}',
      },
    ],
  });
  await expect(page.locator('.dk-stage .dk-fact').first()).toHaveText('1,900 hours');
  await engine.tool('set_data', {
    path: 'sample.deck',
    slide: 3,
    element: 'e-chart',
    csv: 'data/hours.csv',
  });
  await expect(page.locator('.dk-stage svg').getByText('900', { exact: true })).toBeVisible();
  await page.locator('.dk-thumb').nth(2).click();
  await page.keyboard.press('Control+c');

  const other = await context.newPage();
  await open(other, 1, 'other.deck');
  await other.locator('.dk-thumb').nth(0).focus();
  await other.keyboard.press('Control+v');
  await expect(other.locator('.dk-thumb')).toHaveCount(8);
  await expect
    .poll(async () => (await elements(2, 'other.deck')).find((e) => e.id === 'e-chart')?.data)
    .toEqual({ csv: 'data/hours-2.csv' });
  await expect(other.locator('.dk-stage svg').getByText('900', { exact: true })).toBeVisible();
  expect(existsSync(join(engine.root, 'other.deck/data/hours-2.csv'))).toBe(true);
  const pasted = await elements(2, 'other.deck');
  expect(pasted.find((e) => e.id === 'e-title')).toMatchObject({
    text: 'Frees 1,900 hours of [all hours]',
  });

  // An element of a zone takes the same zone when it is free, over a placeholder.
  await press(page, 'e-chart');
  await page.keyboard.press('Control+c');
  await other.keyboard.press('Alt+n');
  await expect(other.locator('.dk-thumb')).toHaveCount(9);
  await expect(other.locator('.dk-stage g[data-id="e-main"]').first()).toBeVisible();
  await other.keyboard.press('Control+v');
  await expect
    .poll(async () => (await elements(3, 'other.deck')).map((e) => [e.type, e.zone, e.box]))
    .toEqual([
      ['placeholder', 'title', undefined],
      ['chart', 'main', undefined],
    ]);
});

test('text and cells from other programs become text and a table', async ({ page }) => {
  await open(page, 7);
  const paste = (text: string) =>
    page.evaluate((text) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData('text/plain', text);
      dispatchEvent(new ClipboardEvent('paste', { clipboardData, cancelable: true }));
    }, text);
  await paste('Queue\tDays\r\nNew\t9\r\n');
  await expect
    .poll(async () => (await elements(7)).at(-1))
    .toMatchObject({
      type: 'table',
      rows: [
        ['Queue', 'Days'],
        ['New', '9'],
      ],
    });
  await paste('Nine days\r\n');
  await expect
    .poll(async () => (await elements(7)).at(-1))
    .toMatchObject({ type: 'text', text: 'Nine days' });
});

test('a copy never hides, takes a title twice or reads another file of the same name', async ({
  page,
}) => {
  await open(page, 5);
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  const before = await elements(5);
  const added = async () => (await elements(5)).filter((e) => !before.some((b) => b.id === e.id));
  const paste = (html: string, text = 'x') =>
    page.evaluate(
      ([html, text]) => {
        const clipboardData = new DataTransfer();
        clipboardData.setData('text/html', html!);
        clipboardData.setData('text/plain', text!);
        dispatchEvent(new ClipboardEvent('paste', { clipboardData, cancelable: true }));
      },
      [html, text],
    );

  // A line that joins two shapes, copied on its own, lies beside the first.
  await press(page, 'e-a');
  await press(page, 'e-b', ['Shift']);
  await expect(page.locator('.dk-selection')).toHaveCount(2);
  await page.keyboard.press('Alt+l');
  await expect.poll(async () => (await added()).length).toBe(1);
  const line = (await added())[0]!.id;
  await expect(page.locator(`.dk-selection[data-element="${line}"]`)).toBeVisible();
  await page.keyboard.press('Control+d');
  await expect.poll(async () => (await added()).length).toBe(2);
  const copy = (await added())[1]! as unknown as { from: { x: number }; to: { x: number } };
  expect(copy.from.x).toBeCloseTo(4.2 + 0.25, 1);

  // In a group with one of the shapes too, once the other is left behind.
  await press(page, 'e-a');
  await page.locator('.dk-overlay').click({
    modifiers: ['Shift'],
    position: await middleOf(page, line),
  });
  await expect(page.locator('.dk-selection')).toHaveCount(2);
  await page.keyboard.press('Control+g');
  await expect.poll(async () => (await elements(5)).some((e) => e.type === 'group')).toBe(true);
  await page.keyboard.press('Control+d');
  await expect
    .poll(async () => {
      const group = (await elements(5)).filter((e) => e.type === 'group')[1];
      return (group?.children as Element[] | undefined)?.find((e) => e.type === 'connector')?.to;
    })
    .toHaveProperty('x');

  // A title that was moved is still the title once it is cut and pasted back.
  await page.keyboard.press('PageUp');
  await expect(page.locator('.dk-stage .dk-slide')).toHaveAttribute('data-slide', 's-mix');
  await press(page, 'e-title');
  await page.keyboard.press('ArrowDown');
  await expect.poll(async () => (await elements(4))[0]!.box).toBeTruthy();
  await page.keyboard.press('Control+x');
  await expect.poll(async () => (await elements(4)).some((e) => e.zone === 'title')).toBe(false);
  await page.keyboard.press('Control+v');
  await expect.poll(async () => (await elements(4)).at(-1)).toMatchObject({ zone: 'title' });
  await page.keyboard.press('Control+v');
  await expect
    .poll(async () => (await elements(4)).at(-1))
    .toMatchObject({ style: { size: 'title' } });
  expect((await elements(4)).filter((e) => e.zone === 'title')).toHaveLength(1);

  // From another project, a chart's file stays behind, and its own rows come along.
  const clip = {
    from: { origin: 'http://127.0.0.1:1', deck: 'sample.deck' },
    files: ['data/hours.csv'],
    elements: [
      {
        element: { id: 'e-x', type: 'chart', zone: 'main', data: { csv: 'data/hours.csv' } },
        box: { x: 1, y: 2, w: 4, h: 3 },
      },
    ],
  };
  const html = JSON.stringify(clip).replaceAll('"', '&quot;');
  await paste(`<div data-deck-canvas="${html}">x</div>`);
  await expect
    .poll(async () => (await elements(4)).at(-1))
    .toMatchObject({ type: 'placeholder', text: '`data/hours.csv` did not come along' });
  await expect(page.locator('.dk-note')).toContainText('another project');
});

test('what was dragged off a card, and its lines, go along with it and with its copies', () => {
  const line = { id: 'l', type: 'connector', from: { element: 'n' }, to: { x: 3, y: 2 } };
  const note = { id: 'n', type: 'text', text: 'A note', moved: { x: 2, y: 2, w: 1, h: 1 } };
  const card = { id: 'c', type: 'box', children: [note, line] };
  const slide = { id: 's', elements: [{ id: 'r', type: 'box', children: [card] }] };
  const on = { x: 1, y: 1, w: 4, h: 3 };

  const there = placed(card as never, { ...on, x: 2 }, on) as unknown as typeof card;
  expect(there.children[0]).toMatchObject({ moved: { x: 3, y: 2 } });
  expect(there.children[1]).toMatchObject({ from: { element: 'n' }, to: { x: 4, y: 2 } });

  const doc = new Y.Doc();
  const { elements: _own, ...meta } = slide;
  doc.getMap('slides').set('s', JSON.stringify({ ...meta, elements: ['r'] }));
  doc.getMap('elements').set('s/r', JSON.stringify(slide.elements[0]));
  const read = (id: string) => JSON.parse(doc.getMap('elements').get(`s/${id}`) as string);

  // Pasted beside the first one, a step aside.
  const [copy] = pasteElements(doc, slide as never, [{ element: card, box: on }] as never, [], [
    [1, 1],
  ] as never);
  const pasted = read(copy!);
  const step = pasted.box.x - on.x;
  expect(step).toBeGreaterThan(0);
  expect(pasted.children[0].moved.x).toBeCloseTo(2 + step);
  expect(pasted.children[1].to.x).toBeCloseTo(3 + step);

  // Repeated in its row, all of the copy stands in the copy.
  repeated(doc, slide as never, ['c']);
  const [first, second] = read('r').children;
  expect(first.children[0].moved).toBeDefined();
  expect(second.children[0].moved).toBeUndefined();
});

import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';
import { distributed, reordered, spots } from '../src/arrange';
import { keepNeighbours } from '../src/edit';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Placed {
  id: string;
  type: string;
  zone?: string;
  box?: { x: number; y: number; w: number; h: number };
  children?: Placed[];
}
const elements = async (n: number) =>
  (
    await engine.tool<{ slide: { elements: Placed[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements;
const ids = async () => (await elements(5)).map((e) => e.id);
const box = async (id: string) => (await elements(5)).find((e) => e.id === id)?.box;

async function pick(page: Page, ...list: string[]) {
  await page.keyboard.press('Escape');
  for (const [i, id] of list.entries()) {
    const at = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
    await page.locator('.dk-overlay').click({
      position: await page
        .locator('.dk-overlay')
        .boundingBox()
        .then((o) => ({ x: at.x + at.width / 2 - o!.x, y: at.y + at.height / 2 - o!.y })),
      modifiers: i > 0 ? ['Shift'] : [],
    });
  }
  await expect(page.locator('.dk-selection')).toHaveCount(list.length);
}

test('the person groups, orders, lines up and spaces out elements', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(4).click();
  await expect(page.locator('.dk-stage g[data-id="e-a"]').first()).toBeVisible();
  expect(await ids()).toEqual(['e-title', 'e-a', 'e-b', 'e-c', 'e-gap']);
  const start = await elements(5);

  // Line up two by their right edges; undo is one step.
  await pick(page, 'e-a', 'e-gap');
  await page.keyboard.press('Alt+Shift+ArrowRight');
  await expect.poll(() => box('e-a')).toEqual({ x: 8.2, y: 2.6, w: 3.6, h: 1.4 });
  await page.keyboard.press('Control+z');
  await expect.poll(() => elements(5)).toEqual(start);

  // Space three out between the outer two.
  await pick(page, 'e-b');
  for (let i = 0; i < 2; i++) await page.keyboard.press('ArrowRight');
  await pick(page, 'e-a', 'e-b', 'e-c');
  await page.keyboard.press('Alt+Shift+X');
  await expect.poll(async () => (await box('e-b'))?.x).toBe(4.4);

  // One group in the front one's place; it stays selected, and nothing is drawn elsewhere.
  const at = await page.locator('.dk-stage g[data-id="e-b"]').first().boundingBox();
  await page.keyboard.press('Control+g');
  await expect.poll(async () => (await ids()).length).toBe(3);
  const group = (await elements(5))[1]!;
  expect(group.type).toBe('group');
  expect(group.children?.map((e) => e.id)).toEqual(['e-a', 'e-b', 'e-c']);
  await expect(page.locator(`.dk-selection[data-element="${group.id}"]`)).toBeVisible();
  expect(await page.locator('.dk-stage g[data-id="e-b"]').first().boundingBox()).toEqual(at);

  await page.keyboard.press('Control+[');
  await expect.poll(ids).toEqual([group.id, 'e-title', 'e-gap']);
  await page.keyboard.press('Control+Shift+]');
  await expect.poll(ids).toEqual(['e-title', 'e-gap', group.id]);

  await page.keyboard.press('Control+Shift+g');
  await expect.poll(ids).toEqual(['e-title', 'e-gap', 'e-a', 'e-b', 'e-c']);
  await expect(page.locator('.dk-selection')).toHaveCount(3);
});

test('a moved title stays the title, and goes back to its place', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await expect(page.locator('.dk-stage g[data-id="e-title"]').first()).toBeVisible();
  const title = async () => (await elements(1)).find((e) => e.id === 'e-title')!;
  await pick(page, 'e-title');
  await page.keyboard.press('ArrowDown');
  await expect.poll(async () => !!(await title()).box).toBe(true);
  expect((await title()).zone).toBe('title');
  await page.keyboard.press('Alt+Shift+0');
  await expect.poll(async () => (await title()).box).toBeUndefined();
});

test('reordering keeps the order of what is picked', () => {
  const order = ['a', 'b', 'c', 'd', 'e'];
  expect(reordered(order, ['a', 'c'], 'forward')).toEqual(['b', 'a', 'd', 'c', 'e']);
  expect(reordered(order, ['d', 'e'], 'forward')).toEqual(order);
  expect(reordered(order, ['a', 'c'], 'backward')).toEqual(['a', 'c', 'b', 'd', 'e']);
  expect(reordered(order, ['d', 'b'], 'front')).toEqual(['a', 'c', 'e', 'b', 'd']);
  expect(reordered(order, ['d', 'b'], 'back')).toEqual(['b', 'd', 'a', 'c', 'e']);
});

test('spacing out evens the gaps between boxes of any size', () => {
  const at = (x: number, w: number) => ({ x, y: 0, w, h: 1 });
  const out = distributed(
    new Map([
      ['a', at(0, 2)],
      ['c', at(9, 1)],
      ['b', at(3, 3)],
    ]),
    'x',
  );
  expect([...out].map(([id, b]) => [id, b.x])).toEqual([
    ['a', 0],
    ['b', 4],
    ['c', 9],
  ]);
});

test('commands start from where things are now, and leave a zone’s other elements alone', () => {
  const box = (x: number, y: number, w = 4, h = 2) => ({ x, y, w, h });
  const text = (id: string, more = {}) => ({ id, type: 'text', zone: 'main', ...more });
  const slide = { id: 's', layout: 'title-only', elements: [text('a'), text('b')] };
  const drawn = new Map([
    ['a', { place: box(1, 1), drawn: box(1, 1, 4, 1) }],
    ['b', { place: box(1, 4), drawn: box(1, 4) }],
  ]);
  const moved = { ...slide, elements: [text('a', { box: box(3, 1) }), text('b')] };
  expect(spots(moved, ['a'], drawn).get('a')).toEqual({ place: box(3, 1), drawn: box(3, 1, 4, 1) });

  const places = new Map([...drawn].map(([id, s]) => [id, s.place]));
  expect(keepNeighbours(slide, ['a'], places)).toEqual([text('b', { box: box(1, 4) })]);
  expect(keepNeighbours(moved, ['a'], places)).toEqual([]);
});

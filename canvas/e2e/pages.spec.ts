// The three pages made of rows, grids and cards: a box dragged anywhere stays there, nothing else
// moves, and it can go back.
import { expect, test, type Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Engine } from './engine';
import { readSlide } from './files';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start('canvas/e2e/pages.deck');
});
test.afterEach(() => engine.stop());

const pages = { status: 1, journey: 2, swimlane: 3 };

async function open(page: Page, name: keyof typeof pages) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(pages[name] - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide > svg')).toBeVisible();
}

interface At {
  x: number;
  y: number;
}

/** Where every part of the slide is drawn, in pixels of the slide, by its id. */
const drawn = (page: Page) =>
  page.evaluate(() => {
    const svg = document.querySelector('.dk-stage .dk-slide > svg')!;
    const on = svg.getBoundingClientRect();
    const by = 1280 / on.width;
    const all: Record<string, At> = {};
    for (const g of svg.querySelectorAll('g[data-id]')) {
      // A row paints nothing itself, and a card is where its own paint is, not what it holds.
      const own = [...g.children].find(
        (e) => !e.matches('[data-id]') && !e.querySelector('[data-id]'),
      );
      const r = own?.getBoundingClientRect();
      if (r && r.width + r.height > 0)
        all[g.getAttribute('data-id')!] ??= { x: (r.x - on.x) * by, y: (r.y - on.y) * by };
    }
    return all;
  });

/** Where a part is drawn with all that it holds, in pixels of the slide. */
const whole = (page: Page, id: string) =>
  page.evaluate((of) => {
    const svg = document.querySelector('.dk-stage .dk-slide svg')!;
    const on = svg.getBoundingClientRect();
    const r = svg.querySelector(`g[data-id="${of}"]`)!.getBoundingClientRect();
    return { x: ((r.x - on.x) * 1280) / on.width, y: ((r.y - on.y) * 1280) / on.width };
  }, id);

const words = (page: Page, text: string) =>
  page.locator('.dk-stage .dk-slide text', { hasText: text }).first();

/** Take the box that holds the words, and pull it by a distance in pixels of the slide. */
async function pull(page: Page, text: string, by: At, outward = 0) {
  const on = (await page.locator('.dk-stage .dk-slide > svg').boundingBox())!;
  const at = (await words(page, text).boundingBox())!;
  const [x, y] = [at.x + at.width / 3, at.y + at.height / 2];
  await page.mouse.move(x, y);
  // Ctrl takes the innermost part, and keeps it from snapping to the others.
  await page.keyboard.down('Control');
  await page.mouse.click(x, y);
  await page.keyboard.up('Control');
  for (let i = 0; i < outward; i += 1) await page.keyboard.press('Escape');
  const id = (await page.locator('.dk-selection').first().getAttribute('data-element'))!;
  const was = await whole(page, id);
  await page.mouse.down();
  await page.keyboard.down('Control');
  const scale = on.width / 1280;
  await page.mouse.move(x + (by.x * scale) / 2, y + (by.y * scale) / 2, { steps: 3 });
  await page.mouse.move(x + by.x * scale, y + by.y * scale, { steps: 3 });
  await page.mouse.up();
  await page.keyboard.up('Control');
  return { id, was };
}

/** Where the words stand in the PowerPoint file, in pixels of the slide. */
async function exported(slide: number, text: string): Promise<At> {
  const out = await engine.tool<{ file: string }>('export', {
    path: 'sample.deck',
    format: 'pptx',
  });
  const xml = execFileSync('unzip', [
    '-p',
    join(engine.root, out.file),
    `ppt/slides/slide${slide}.xml`,
  ]).toString();
  const shape = xml.split('<p:sp>').find((sp) => sp.includes(`>${text}`));
  const off = /<a:off x="(-?\d+)" y="(-?\d+)"/.exec(shape!)!;
  return { x: Number(off[1]) / 9525, y: Number(off[2]) / 9525 };
}

const slide = async (id: string) =>
  (await engine.tool<{ slide: object }>('read_slide', { path: 'sample.deck', slide: id })).slide;

const near = (a: At, b: At) => Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1;

const cases = [
  { from: 'a row', on: 'status', text: '2,340', outward: 1, by: { x: 90, y: 300 } },
  { from: 'inside a card', on: 'status', text: 'Hold the', outward: 0, by: { x: -60, y: -220 } },
  { from: 'a grid', on: 'journey', text: 'Get the water', outward: 0, by: { x: 260, y: 130 } },
  { from: 'a grid of cards', on: 'swimlane', text: 'Visit if', outward: 0, by: { x: 200, y: 70 } },
] as const;

for (const { from, on, text, outward, by } of cases)
  test(`a box dragged from ${from} on the ${on} page stays where it is dropped`, async ({
    page,
  }) => {
    await open(page, on);
    const file = `s-${on}`;
    const was = await slide(file);
    const before = await drawn(page);
    const placed = await exported(pages[on], text);

    const { id, was: at } = await pull(page, text, by, outward);
    await expect.poll(() => readSlide(engine.root, file)).toContain('data-moved');
    const after = await drawn(page);
    expect(near(await whole(page, id), { x: at.x + by.x, y: at.y + by.y })).toBe(true);
    const inside = await page.evaluate((of) => {
      const g = document.querySelector(`.dk-stage .dk-slide g[data-id="${of}"]`)!;
      return [...g.querySelectorAll('[data-id]')].map((e) => e.getAttribute('data-id')!);
    }, id);
    const others = Object.keys(before).filter(
      (other) =>
        other !== id &&
        !inside.includes(other) &&
        !near(before[other]!, after[other] ?? { x: NaN, y: NaN }),
    );
    expect(others).toEqual([]);

    // PowerPoint has it in the same place.
    const now = await exported(pages[on], text);
    expect(near(now, { x: placed.x + by.x, y: placed.y + by.y })).toBe(true);

    // Undo gives the earlier slide again, and so does putting it back.
    await page.keyboard.press('Control+z');
    await expect.poll(() => slide(file)).toEqual(was);
    await page.keyboard.press('Control+Shift+z');
    await expect.poll(() => readSlide(engine.root, file)).toContain('data-moved');
    await page.reload();
    await page
      .locator('.dk-thumb')
      .nth(pages[on] - 1)
      .click();
    await words(page, text).click({ force: true });
    await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', id);
    await page.keyboard.press('Alt+Shift+0');
    await expect.poll(() => slide(file)).toEqual(was);
    expect(await drawn(page)).toEqual(before);
  });

test('the others fill the gap when asked to, and make room again', async ({ page }) => {
  await open(page, 'status');
  const before = await drawn(page);
  const { id } = await pull(page, '2,340', { x: 90, y: 300 }, 1);
  const gap = page.getByRole('button', { name: 'Close the gap' });
  await gap.click();
  await expect.poll(() => readSlide(engine.root, 's-status')).toMatch(/data-moved="[^"]* closed"/);
  const closed = await drawn(page);
  expect(Object.keys(before).some((other) => !near(before[other]!, closed[other]!))).toBe(true);
  // Dragged on, it stays out of the row.
  const { x, y } = await whole(page, id);
  await pull(page, '2,340', { x: 40, y: -30 }, 1);
  expect(near(await whole(page, id), { x: x + 40, y: y - 30 })).toBe(true);

  await page.getByRole('button', { name: 'Keep the gap' }).click();
  await page.getByRole('button', { name: 'Put back' }).click();
  await expect.poll(() => readSlide(engine.root, 's-status')).not.toContain('data-moved');
  expect(await drawn(page)).toEqual(before);
});

test('a line shows where a box goes between two others, and it goes there', async ({ page }) => {
  await open(page, 'status');
  const order = () => {
    const file = readSlide(engine.root, 's-status');
    return ['2,340', '71%', '$1.1M'].sort((a, b) => file.indexOf(a) - file.indexOf(b));
  };
  const at = async (text: string) => (await words(page, text).boundingBox())!;
  const from = await at('2,340');
  const last = await at('$1.1M');
  await page.mouse.click(from.x + 8, from.y + 8);
  await page.keyboard.press('Escape');
  await page.mouse.move(from.x + 8, from.y + 8);
  await page.mouse.down();
  await page.mouse.move(from.x + 40, from.y + 8, { steps: 3 });
  await page.mouse.move(last.x - 5, last.y + 8, { steps: 6 });
  await expect(page.locator('.dk-drop')).toBeVisible();
  await page.mouse.up();
  await expect.poll(order).toEqual(['71%', '2,340', '$1.1M']);
  expect(readSlide(engine.root, 's-status')).not.toContain('data-moved');
  await page.keyboard.press('Control+z');
  await expect.poll(() => words(page, '2,340').boundingBox()).toEqual(from);
});

test('words are typed where they stand, in a paragraph, a cell and a card', async ({ page }) => {
  await open(page, 'status');
  const type = async (at: string, more: string) => {
    await words(page, at).dblclick({ force: true });
    await expect(page.locator('.dk-typing')).toBeVisible();
    await page.keyboard.press('Control+End');
    await page.keyboard.type(more);
    await page.keyboard.press('Escape');
    await expect(page.locator('.dk-typing')).toHaveCount(0);
  };
  await type('Four of six', ' It is late.');
  await type('Off track', ' now');
  await type('Hold the', ' for now');
  const file = () => readSlide(engine.root, 's-status');
  await expect.poll(file).toContain('at three regions for now</div>');
  // The strong words, the mark in the cell and the classes are all still there.
  expect(file()).toMatch(
    /class="lead"><b>Four of six workstreams are on track.<\/b> .* needs. It is late.<\/p>/,
  );
  expect(file()).toMatch(/<td class="says"><span class="mark bad"><\/span>Off track now<\/td>/);
});

import { expect, test, type Page } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { freeSpot, iconSpot } from '../src/insert';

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

const elements = async (n: number) =>
  (
    await engine.tool<{ slide: { elements: Element[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements;

/** What the slide holds that it did not start with. */
const added = async (n: number, before: Element[]) =>
  (await elements(n)).filter((e) => !before.some((b) => b.id === e.id));

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide > svg')).toBeVisible();
}

/** A picture file made in the page, wide enough to shrink onto a slide. */
const file = `(async (name, colour) => {
  const canvas = Object.assign(document.createElement('canvas'), { width: 960, height: 480 });
  const g = canvas.getContext('2d');
  g.fillStyle = colour;
  g.fillRect(0, 0, 960, 480);
  const blob = await new Promise((done) => canvas.toBlob(done, 'image/png'));
  const data = new DataTransfer();
  data.items.add(new File([blob], name, { type: 'image/png' }));
  return data;
})`;

test('a new element goes in the free place nearest the middle', () => {
  const size = { w: 2, h: 1 };
  const near = (b: { x: number; y: number }, x: number, y: number) => {
    expect(b.x).toBeCloseTo(x, 6);
    expect(b.y).toBeCloseTo(y, 6);
  };
  const middle = freeSpot(size, []);
  near(middle, 5.6665, 3.8);
  const beside = freeSpot(size, [middle]);
  expect(beside).not.toEqual(middle);
  expect(Math.abs(beside.y - middle.y) >= 1 || Math.abs(beside.x - middle.x) >= 2).toBe(true);
  // One after another stand in line.
  const third = freeSpot(size, [middle, beside]);
  for (const b of [beside, third])
    expect(Math.min(Math.abs(b.x - middle.x), Math.abs(b.y - middle.y))).toBeLessThan(1e-6);
  // On a full slide it still shows, aside from what it would hide.
  const full = { x: 0, y: 0, w: 13.333, h: 7.5 };
  expect(freeSpot(size, [full])).toEqual(middle);
  // It covers the largest thing before a smaller one.
  expect(freeSpot(size, [full, middle])).toEqual(beside);
  // With nowhere clear of either, it is aside from both.
  const most = { x: 0.1, y: 0.1, w: 13, h: 7.2 };
  near(freeSpot({ w: 12, h: 5 }, [full, most, { x: 0.6665, y: 1.8, w: 12, h: 5 }]), 0.9165, 2.05);
  // Dropped near a corner, it stays on the page.
  near(freeSpot(size, [], { x: 13.3, y: 7.4 }), 11.333, 6.5);
});

test('an icon goes where it shows: beside what is drawn, or in the margin', () => {
  const size = { w: 1, h: 1 };
  const chart = { x: 0.6, y: 1.6, w: 12.133, h: 5.4 };
  const columns = [0.7, 5, 9.3].map((x, i) => ({ x, y: 5 - i, w: 3.2, h: 2 + i }));
  const above = iconSpot(size, [chart], [chart], columns);
  expect(above).toMatchObject(size);
  expect(
    columns.every((c) => above.x + 1 <= c.x || c.x + 3.2 <= above.x || above.y + 1 <= c.y),
  ).toBe(true);
  // With the content full of one color, it is smaller and off it.
  const margin = iconSpot(size, [chart], [chart], [chart]);
  expect(margin.w).toBeLessThanOrEqual(1);
  expect(margin.y + margin.h <= chart.y || margin.y >= chart.y + chart.h).toBe(true);
});

test('the person adds text, shapes, lines, tables and icons', async ({ page }) => {
  await open(page, 7);
  const before = await elements(7);

  // Text opens for typing with its words picked, so typing writes over them.
  await page.getByRole('button', { name: 'Insert' }).click();
  await page.getByRole('menuitem', { name: 'Text' }).click();
  await expect(page.getByRole('textbox', { name: 'Text' })).toBeFocused();
  await page.keyboard.type('Nobody owns the queue');
  await page.keyboard.press('Escape');
  await expect
    .poll(() => added(7, before))
    .toMatchObject([{ type: 'text', text: 'Nobody owns the queue' }]);

  // Two shapes by key; Enter types in the one selected.
  await page.keyboard.press('Alt+r');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await page.keyboard.type('Triage');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Alt+o');
  await expect.poll(async () => (await added(7, before)).length).toBe(3);
  const [, rect, ellipse] = await added(7, before);
  expect(rect).toMatchObject({ type: 'shape', shape: 'rect', text: 'Triage' });
  expect(ellipse).toMatchObject({ type: 'shape', shape: 'ellipse' });

  // With both selected, a line joins them.
  await page.locator(`.dk-stage g[data-id="${rect!.id}"]`).first().click({ force: true });
  await page
    .locator(`.dk-stage g[data-id="${ellipse!.id}"]`)
    .first()
    .click({ force: true, modifiers: ['Shift'] });
  await expect(page.locator('.dk-selection')).toHaveCount(2);
  await page.keyboard.press('Alt+l');
  await expect
    .poll(async () => (await added(7, before))[3])
    .toMatchObject({
      type: 'connector',
      from: { element: rect!.id },
      to: { element: ellipse!.id },
    });
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Alt+l');
  await expect.poll(async () => (await added(7, before))[4]).toMatchObject({ arrow: 'none' });
  // Another goes beside the first, where it shows.
  await page.keyboard.press('Alt+l');
  await expect.poll(async () => (await added(7, before)).length).toBe(6);
  const [one, two] = (await added(7, before)).slice(4);
  expect(two!.from).not.toEqual(one!.from);

  await page.keyboard.press('Alt+Shift+T');
  await expect.poll(async () => (await added(7, before))[6]).toMatchObject({ type: 'table' });
  await page.keyboard.press('Escape');

  await page.keyboard.press('Alt+i');
  await page.keyboard.type('shield check');
  await expect(page.getByRole('option').first()).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect
    .poll(async () => (await added(7, before))[7])
    .toMatchObject({ type: 'icon', icon: 'shield-check' });

  // Two at once do not land on each other.
  await page.evaluate(() => {
    for (let i = 0; i < 2; i++)
      dispatchEvent(new KeyboardEvent('keydown', { key: 'r', code: 'KeyR', altKey: true }));
  });
  await expect.poll(async () => (await added(7, before)).length).toBe(10);
  const [a, b] = (await added(7, before)).slice(8);
  expect(a!.box).not.toEqual(b!.box);
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await added(7, before)).length).toBe(8);
  const icon = (await added(7, before))[7]!;
  await page.locator(`.dk-stage g[data-id="${icon.id}"]`).first().click({ force: true });

  // What was added has the keys, so it goes away again as easily; undo brings it back.
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Delete');
  await expect.poll(async () => (await added(7, before)).length).toBe(7);
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await added(7, before)).length).toBe(8);
});

test('pictures are pasted, dropped or picked, and kept with the deck', async ({ page }) => {
  // Listening from the start: asked for only as the key goes down, the key can get there first.
  page.on('filechooser', () => {});
  await open(page, 5);
  const before = await elements(5);
  await page.evaluate(`(async () => {
    const clipboardData = await ${file}('image.png', 'teal');
    dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
  })()`);
  await expect
    .poll(() => added(5, before))
    .toMatchObject([{ type: 'image', src: 'assets/image.png', box: { w: 5.5, h: 2.75 } }]);
  await expect(page.locator('.dk-stage image')).toHaveCount(1);

  // Dropped, it lands where the pointer is.
  await page.locator('.dk-overlay').evaluate(async (overlay, make) => {
    const dataTransfer = (await (0, eval)(make)('Two teams.png', 'orange')) as DataTransfer;
    const r = overlay.getBoundingClientRect();
    const at = { clientX: r.left + r.width / 4, clientY: r.top + r.height / 2 };
    overlay.dispatchEvent(
      new DragEvent('drop', { dataTransfer, ...at, bubbles: true, cancelable: true }),
    );
  }, file);
  await expect.poll(async () => (await added(5, before)).length).toBe(2);
  const dropped = (await added(5, before))[1]!;
  expect(dropped.src).toBe('assets/two-teams.png');
  expect(dropped.box!.x + dropped.box!.w / 2).toBeCloseTo(13.333 / 4, 1);

  // Picked from a new slide's empty text, it takes that place.
  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-thumb')).toHaveCount(8);
  await page.locator('.dk-stage g[data-id="e-main"]').first().click({ force: true });
  const chooser = page.waitForEvent('filechooser');
  await page.keyboard.press('Alt+p');
  const picture = join(engine.root, 'sample.deck/assets/image.png');
  await (await chooser).setFiles(picture);
  await expect
    .poll(async () => (await elements(6)).find((e) => e.id === 'e-main'))
    .toMatchObject({ zone: 'main', type: 'image', src: 'assets/image.png' });
  // The same picture is kept once.
  expect(readdirSync(join(engine.root, 'sample.deck/assets')).sort()).toEqual([
    'image.png',
    'two-teams.png',
  ]);

  // Say what it shows; Escape gives up what was typed.
  const alt = page.getByRole('textbox', { name: 'What it shows' });
  await alt.fill('A draft');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect(alt).toHaveValue('');
  await alt.fill('A teal block');
  await page.keyboard.press('Enter');
  await expect
    .poll(async () => (await elements(6)).find((e) => e.id === 'e-main')?.alt)
    .toBe('A teal block');

  // What is not a picture says so and changes nothing.
  await page.locator('input[type="file"]').setInputFiles({
    name: 'notes.png',
    mimeType: 'image/png',
    buffer: Buffer.from('not a picture'),
  });
  await expect(page.locator('.dk-note')).toContainText('Not every picture could be added');
  expect((await elements(6)).length).toBe(2);
});

test('a new text goes beside the parts of a diagram, not on them', async ({ page }) => {
  await open(page, 6);
  const parts = page.locator('.dk-editor g[data-id="e-flow"] :is(rect, ellipse, text)');
  await expect(parts.first()).toBeAttached();
  await page.keyboard.press('Alt+t');
  const box = (await page.locator('.dk-retype').boundingBox())!;
  const slide = (await page.locator('.dk-editor').boundingBox())!;
  for (const part of await parts.all()) {
    const at = (await part.boundingBox())!;
    if (at.width * at.height > 0.5 * slide.width * slide.height) continue;
    const apart =
      at.x + at.width <= box.x ||
      box.x + box.width <= at.x ||
      at.y + at.height <= box.y ||
      box.y + box.height <= at.y;
    expect(apart).toBe(true);
  }
});

import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start('examples/shapes.deck');
});
test.afterAll(() => engine.stop());

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
interface Read {
  slide: {
    elements: { id: string; box?: Box; from?: unknown; to?: unknown }[];
  };
}

const element = async (slide: number, id: string) =>
  (await engine.tool<Read>('read_slide', { path: 'sample.deck', slide })).slide.elements.find(
    (e) => e.id === id,
  );

test('a line is picked on the line and moves by its free ends; a table keeps its place', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  const stage = async () => (await page.locator('.dk-overlay').boundingBox())!;
  const at = async (x: number, y: number) => {
    const s = await stage();
    return [s.x + (x / 13.333) * s.width, s.y + (y / 7.5) * s.height] as const;
  };
  const drag = async (from: readonly [number, number], to: readonly [number, number]) => {
    await page.mouse.move(...(await at(...from)));
    await page.mouse.down();
    await page.mouse.move(...(await at(from[0] + 0.1, from[1] + 0.1)));
    await page.mouse.move(...(await at(...to)));
    await page.mouse.up();
  };

  // A table moved by half an inch keeps the height its place gives it, not that of its rows.
  await expect(page.locator('.dk-stage g[data-id="e-table"]').first()).toBeVisible();
  await drag([3, 2.6], [3, 3.1]);
  await expect.poll(async () => (await element(1, 'e-table'))?.box?.y).toBe(2.5);
  expect((await element(1, 'e-table'))?.box?.h).toBeCloseTo(4.7, 5);

  await page.locator('[data-slide="s-team"]').first().click();
  await expect(page.locator('.dk-stage g[data-id="e-c6"]').first()).toBeVisible();

  // Beside the slanted line, inside its box, nothing is picked; on it, the line is.
  await page.mouse.click(...(await at(10.8, 5.85)));
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await page.mouse.click(...(await at(10, 6.05)));
  await expect(page.locator('.dk-selection[data-element="e-c6"]')).toBeVisible();
  // It has an end to pull on either side, and no corners.
  await expect(page.locator('.dk-handle')).toHaveCount(2);
  await expect(page.locator('.dk-end')).toHaveCount(2);
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await expect.poll(async () => (await element(2, 'e-c6'))?.from).toEqual({ x: 11, y: 6.15 });

  // A line between two elements follows them, so dragging it changes nothing.
  const before = await element(2, 'e-c4');
  await drag([4.72, 4.35], [4.72, 5]);
  await expect(page.locator('.dk-selection[data-element="e-c4"]')).toBeVisible();
  expect(await element(2, 'e-c4')).toEqual(before);

  // Taking out the lead takes its lines with it, and one undo brings all of it back.
  await page.mouse.click(...(await at(6.6, 2.2)));
  await page.keyboard.press('Delete');
  await expect.poll(async () => await element(2, 'e-c1')).toBeUndefined();
  expect(await element(2, 'e-c3')).toBeUndefined();
  expect(await element(2, 'e-c4')).toBeTruthy();
  await page.keyboard.press('Control+z');
  await expect.poll(async () => await element(2, 'e-c3')).toBeTruthy();
  expect(await element(2, 'e-lead')).toBeTruthy();
});

test('a picture loads from the deck folder, and moving it keeps the box it was given', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  const loaded = page.waitForResponse((r) => /deck\/asset.*hills/.test(r.url()));
  await page.goto(link);
  await page.locator('[data-slide="s-pictures"]').first().click();
  const picture = page.locator('.dk-stage g[data-id="e-panel"] image');
  await expect(picture).toHaveAttribute('aria-label', 'Four rising white bars on a blue panel');
  const response = await loaded;
  expect([response.status(), response.headers()['content-type']]).toEqual([200, 'image/jpeg']);

  const box = (await picture.boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.keyboard.press('ArrowDown');
  await expect
    .poll(async () => (await element(5, 'e-panel'))?.box)
    .toEqual({ x: 8.3, y: 1.825, w: 4.4, h: 4.2 });

  // The panel says how large the picture is, not the box around it, and keeps its shape.
  const size = (side: string) => page.getByRole('textbox', { name: `${side}, in inches` });
  await expect(size('Width')).toHaveValue('4.4');
  await expect(size('Height')).toHaveValue('2.44');
  await size('Width').fill('3.6');
  await size('Width').press('Enter');
  await expect.poll(async () => (await element(5, 'e-panel'))?.box?.h).toBeCloseTo(2, 2);
  await expect(size('Height')).toHaveValue('2');

  // Dragging a corner keeps the picture's shape: what is drawn is what is written.
  const handle = (await page.locator('.dk-handle-se').boundingBox())!;
  await page.mouse.move(handle.x + 5, handle.y + 5);
  await page.mouse.down();
  await page.mouse.move(handle.x - 40, handle.y + 5);
  await page.mouse.move(handle.x - 100, handle.y - 60);
  await page.mouse.up();
  await expect.poll(async () => (await element(5, 'e-panel'))?.box?.w).toBeLessThan(4);
  const after = (await element(5, 'e-panel'))!.box!;
  expect(after.w / after.h).toBeCloseTo(1.8, 3);
});

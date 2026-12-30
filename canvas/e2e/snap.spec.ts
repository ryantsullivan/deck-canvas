import { expect, test } from '@playwright/test';
import { Engine } from './engine';
import { settleMove, settleResize } from '../src/snapping';

const box = (x: number, y: number, w: number, h: number) => ({ x, y, w, h });
const REACH = 0.07;

test('a drag settles on what is around it, at an equal gap, or on the grid', () => {
  const others = [box(1, 1, 2, 1), box(4, 1, 2, 1)];
  const settled = (b: ReturnType<typeof box>, x: number, y: number) =>
    settleMove(b, { x, y }, { others, zones: [] }, REACH);

  // Its left edge meets another's; the guide runs from one to the other.
  const left = settled(box(9, 4, 1.3, 1), -4.96, 0.03);
  expect(9 + left.delta.x).toBeCloseTo(4, 9);
  expect(4 + left.delta.y).toBe(4);
  expect(left.guides).toEqual([{ kind: 'line', axis: 'x', at: 4, size: 0, from: 1, to: 5 }]);

  // Next in the row, a gap like the one between the others.
  const even = settled(box(9, 1.2, 1.3, 1), -1.95, -0.21);
  expect(9 + even.delta.x).toBeCloseTo(7, 9);
  expect(1.2 + even.delta.y).toBeCloseTo(1, 9);
  const gaps = even.guides.filter((g) => g.kind === 'gap');
  expect(gaps.map((g) => [g.at, g.size])).toEqual([
    [6, 1],
    [3, 1],
  ]);

  // Nothing near: the grid.
  const free = settled(box(8, 4, 1.3, 1.1), 0.7, 0.98);
  expect([8 + free.delta.x, 4 + free.delta.y]).toEqual([8.75, 5]);
  expect(free.guides).toEqual([]);

  // A corner meets an edge on one side, and keeps to the grid on the other.
  const corner = { left: false, top: false };
  const wide = settleResize(
    box(1, 3, 1, 1),
    { x: 0.95, y: 0.4 },
    corner,
    { others, zones: [] },
    REACH,
  );
  expect(wide.delta).toEqual({ x: 1, y: 0.375 });
  expect(wide.guides).toHaveLength(1);
});

test('guides show while an element is dragged beside others, and go when it is dropped', async ({
  page,
}) => {
  const engine = await Engine.start();
  try {
    const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(link);
    await page.locator('.dk-thumb').nth(4).click();
    const part = page.locator('.dk-stage g[data-id="e-c"]').first();
    await expect(part).toBeVisible();
    const at = (await part.boundingBox())!;
    const inch = (await page.locator('.dk-overlay').boundingBox())!.width / 13.333;
    const from = { x: at.x + at.width / 2, y: at.y + at.height / 2 };
    const guides = page.locator('.dk-guide');
    const read = async () =>
      (
        await engine.tool<{ slide: { elements: { id: string; box?: { x: number } }[] } }>(
          'read_slide',
          { path: 'sample.deck', slide: 5 },
        )
      ).slide.elements.find((e) => e.id === 'e-c')!.box!.x;

    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 20, from.y + 20);
    // Two pixels short of the place under the first arrow.
    await page.mouse.move(from.x - 7.6 * inch + 2, from.y + 3.13 * inch);
    await expect(guides.first()).toBeVisible();
    // The slide is laid out with it where it would land, before anything is written.
    await expect.poll(async () => (await part.boundingBox())!.x).toBeLessThan(at.x - 7 * inch);
    expect(await read()).toBe(8.2);
    await page.mouse.up();
    await expect(guides).toHaveCount(0);
    await expect.poll(read).toBeCloseTo(0.6, 6);

    // With Control held it goes exactly where it is put.
    const now = (await part.boundingBox())!;
    const start = { x: now.x + now.width / 2, y: now.y + now.height / 2 };
    await page.mouse.move(start.x, start.y);
    await page.mouse.down();
    await page.keyboard.down('Control');
    await page.mouse.move(start.x + 20, start.y);
    await page.mouse.move(start.x + 3, start.y);
    await expect(guides).toHaveCount(0);
    await page.mouse.up();
    await page.keyboard.up('Control');
    await expect.poll(read).toBeCloseTo(0.6 + 3 / inch, 3);
  } finally {
    await engine.stop();
  }
});

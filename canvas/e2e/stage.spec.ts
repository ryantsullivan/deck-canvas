import { expect, test } from '@playwright/test';
import { Engine } from './engine';
import { pressesKeys } from '../../vendor/canvas-design/src/commands';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('zoom keys go by what they type', () => {
  const key = (key: string, code: string, more = {}) =>
    ({
      key,
      code,
      ctrlKey: true,
      metaKey: false,
      altKey: false,
      shiftKey: false,
      ...more,
    }) as KeyboardEvent;
  // A German keyboard, a number pad, and Shift for the plus on a US one.
  expect(pressesKeys(key('-', 'Slash'), 'Mod-Minus', false)).toBe(true);
  expect(pressesKeys(key('ß', 'Minus'), 'Mod-Minus', false)).toBe(false);
  expect(pressesKeys(key('+', 'NumpadAdd'), 'Mod-=', false)).toBe(true);
  expect(pressesKeys(key('+', 'Equal', { shiftKey: true }), 'Mod-=', false)).toBe(true);
});

test('the slide fits the window, zooms where the person points, and the chrome fades as they type', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  const slide = page.locator('.dk-editor');
  await expect(page.locator('.dk-stage svg').first()).toBeVisible();
  const stage = page.locator('.dk-stage');
  const size = async () => (await slide.boundingBox())!;

  // It fits, whichever side of the window is short, and the page itself never scrolls.
  for (const view of [
    { width: 1440, height: 900 },
    { width: 1600, height: 500 },
  ]) {
    await page.setViewportSize(view);
    const [s, room] = [await size(), (await stage.boundingBox())!];
    expect(s.width).toBeLessThanOrEqual(room.width);
    expect(s.height).toBeLessThanOrEqual(room.height);
    expect(Math.min(room.width - s.width, room.height - s.height)).toBeLessThan(60);
    expect(s.width / s.height).toBeCloseTo(16 / 9, 1);
    expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(view.height);
  }

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press('Control+Shift+0');
  await expect.poll(async () => (await size()).width).toBeCloseTo(1280, 0);
  await page.keyboard.press('Control+=');
  await expect.poll(async () => (await size()).width).toBeCloseTo(1600, 0);
  await expect(page.getByRole('button', { name: '125%' })).toBeVisible();

  // Keys pressed faster than the page draws each move a step on from the last.
  await page.keyboard.press('Control+Shift+0');
  await expect(page.getByRole('button', { name: '100%' })).toBeVisible();
  await page.evaluate(async () => {
    for (let i = 0; i < 2; i++) {
      const init = { key: '=', code: 'Equal', ctrlKey: true, bubbles: true, cancelable: true };
      document.body.dispatchEvent(new KeyboardEvent('keydown', init));
      await Promise.resolve();
    }
  });
  await expect.poll(async () => (await size()).width).toBeCloseTo(1920, 0);
  await page.keyboard.press('Control+Minus');
  await expect.poll(async () => (await size()).width).toBeCloseTo(1600, 0);

  // Control and the wheel zoom about the pointer: what is under it stays there.
  const before = await size();
  const at = { x: 900, y: 420 };
  await page.mouse.move(at.x, at.y);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -40);
  await page.keyboard.up('Control');
  await expect.poll(async () => (await size()).width).toBeGreaterThan(1700);
  const after = await size();
  expect((at.x - after.x) / after.width).toBeCloseTo((at.x - before.x) / before.width, 2);
  expect((at.y - after.y) / after.height).toBeCloseTo((at.y - before.y) / before.height, 2);

  await page.keyboard.press('Control+0');
  await expect.poll(async () => (await size()).width).toBeLessThan(1000);

  // Writing at length on the slide fades the chrome; moving the pointer brings it back. A short
  // text leaves it as it is.
  const shell = page.locator('.dc-shell');
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  await page.keyboard.type('Faster');
  await expect(page.locator('.dk-typing')).toContainText('Faster');
  await expect(shell).not.toHaveAttribute('data-typing');
  await page.keyboard.insertText(' and faster'.repeat(24));
  await expect(shell).toHaveAttribute('data-typing', 'true');
  await page.mouse.move(500, 500);
  await expect(shell).not.toHaveAttribute('data-typing');
  await page.keyboard.type(' claims');
  await expect(shell).toHaveAttribute('data-typing', 'true');
  await page.keyboard.press('Enter');
  await expect(shell).not.toHaveAttribute('data-typing');
});

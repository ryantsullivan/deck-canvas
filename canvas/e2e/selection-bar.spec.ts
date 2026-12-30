import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

interface Read {
  slide: { elements: { id: string; text?: string; type: string; style?: object; box?: Box }[] };
}
interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

const elements = async (n: number) =>
  (await engine.tool<Read>('read_slide', { path: 'sample.deck', slide: n })).slide.elements;

/** Open the slide of three steps, and return where one of its elements is. */
async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  const editor = page.locator('.dk-catch');
  await expect(editor).toHaveAttribute('aria-label', new RegExp(`Slide ${n} of`));
  return async (id: string) => {
    const box = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
    return { x: box.x + box.width / 2, y: box.y + box.height / 2, box };
  };
}

test('the bar over a shape sets its size, color and weight, and gives the keys back', async ({
  page,
}) => {
  const at = await open(page, 5);
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  await expect(bar).toHaveCount(0);
  const shape = await at('e-a');
  await page.mouse.move(shape.x, shape.y);
  await expect(page.locator('.dk-hover')).toBeVisible();
  await page.mouse.click(shape.x, shape.y);
  await expect(page.locator('.dk-hover')).toHaveCount(0);
  await expect(bar).toBeVisible();

  // Over the shape and clear of it.
  const over = (await bar.boundingBox())!;
  expect(over.y + over.height).toBeLessThan(shape.box.y);

  await bar.getByRole('button', { name: 'Fill color' }).click();
  await page.getByRole('dialog').getByRole('radio', { name: 'Series 5' }).click({ force: true });
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await bar.getByRole('button', { name: /^Text size/ }).click();
  await page.getByRole('menuitemradio', { name: 'Lede' }).click();
  await expect(bar.getByRole('button', { name: 'Bold' })).toHaveAttribute('aria-pressed', 'false');
  await bar.getByRole('button', { name: 'Bold' }).click();
  await expect(bar.getByRole('button', { name: 'Bold' })).toHaveAttribute('aria-pressed', 'true');
  await expect
    .poll(async () => (await elements(5)).find((e) => e.id === 'e-a'))
    .toMatchObject({
      text: '**Intake**\n**One form, read by the assistant**',
      style: { fill: 'series-5', size: 'lede' },
    });

  // The keys are the slide's all along.
  await page.keyboard.press('Delete');
  await expect(bar).toHaveCount(0);
  await expect.poll(async () => (await elements(5)).some((e) => e.id === 'e-a')).toBe(false);
});

test('a right-click selects what is under it and says what can be done', async ({ page }) => {
  const at = await open(page, 5);
  const shape = await at('e-b');
  await page.mouse.click(shape.x, shape.y, { button: 'right' });
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-b');
  const menu = page.getByRole('menu', { name: 'What is selected' });
  await menu.getByRole('menuitem', { name: 'Order' }).click();
  await page.getByRole('menuitem', { name: 'Send to back' }).click();
  await expect.poll(async () => (await elements(5))[0]!.id).toBe('e-b');

  await page.mouse.click(shape.x, shape.y, { button: 'right' });
  await menu.getByRole('menuitem', { name: 'Delete' }).click();
  await expect.poll(async () => (await elements(5)).some((e) => e.id === 'e-b')).toBe(false);

  // Beside everything, the menu is about the slide.
  const slide = (await page.locator('.dk-editor').boundingBox())!;
  await page.mouse.click(slide.x + 20, slide.y + slide.height - 20, { button: 'right' });
  const about = page.getByRole('menu', { name: 'This slide' });
  await about.getByRole('menuitem', { name: 'Duplicate slide' }).click();
  await expect(page.locator('.dk-thumb')).toHaveCount(8);
});

test('a side resizes one way only', async ({ page }) => {
  const at = await open(page, 5);
  const before = (await elements(5)).find((e) => e.id === 'e-a')!.box!;
  const shape = await at('e-a');
  await page.mouse.click(shape.x, shape.y);
  const side = (await page.locator('.dk-handle-e').boundingBox())!;
  const from = { x: side.x + side.width / 2, y: side.y + side.height / 2 };
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x - 60, from.y + 40, { steps: 4 });
  // The bar is out of the way of what is being changed.
  await expect(page.getByRole('toolbar', { name: 'What is selected' })).toHaveCount(0);
  await page.mouse.up();
  await expect
    .poll(async () => (await elements(5)).find((e) => e.id === 'e-a')!.box!.w)
    .toBeLessThan(before.w);
  const after = (await elements(5)).find((e) => e.id === 'e-a')!.box!;
  expect(after).toEqual({ ...before, w: after.w });
});

test('while the person types, the bar makes the picked words bold and a comment quotes them', async ({
  page,
}) => {
  const at = await open(page, 5);
  const shape = await at('e-b');
  await page.mouse.dblclick(shape.x, shape.y);
  const words = page.getByRole('textbox', { name: 'Text' });
  await expect(words).toBeFocused();
  // The last word, which wraps to a line of its own.
  await page.keyboard.press('Control+End');
  await page.keyboard.press('Shift+Home');
  await page.getByRole('button', { name: 'Bold' }).click();
  await expect(words).toBeFocused();
  await page.getByRole('button', { name: 'Comment on this' }).click();
  await expect(page.locator('.dk-comments textarea')).toBeFocused();
  await expect
    .poll(async () => (await elements(5)).find((e) => e.id === 'e-b')!.text)
    .toMatch(/^Adjuster reviews the \*\*draft\*\*$/m);
});

test('a press in a field while a menu is open keeps the keys there', async ({ page }) => {
  const at = await open(page, 5);
  const shape = await at('e-a');
  await page.mouse.click(shape.x, shape.y);
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  await bar.getByRole('button', { name: 'Fill color' }).click();
  const width = page.getByRole('textbox', { name: 'Width, in inches' });
  await width.click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.waitForTimeout(200);
  await expect(width).toBeFocused();
});

test('on a phone the bar stays inside the window', async ({ page }) => {
  const at = await open(page, 5);
  await page.setViewportSize({ width: 360, height: 700 });
  const shape = await at('e-a');
  await page.mouse.click(shape.x, shape.y);
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  await expect.poll(async () => (await bar.boundingBox())!.width).toBeLessThanOrEqual(344);
  const box = (await bar.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(360);
});

test('the keys stay with the slide after a press on the bar, and after grouping', async ({
  page,
}) => {
  const at = await open(page, 5);
  const shape = await at('e-a');
  await page.mouse.click(shape.x, shape.y);
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  const fill = bar.getByRole('button', { name: 'Fill color' });
  await fill.click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await fill.click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.locator('.dk-catch')).toBeFocused();

  await page.keyboard.press('Control+a');
  await bar.getByRole('button', { name: 'Group' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await expect(page.locator('.dk-catch')).toBeFocused();
});

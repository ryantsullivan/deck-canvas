import { expect, test, type Page } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { Engine } from './engine';
import { editSlide, withAttr } from './files';

let engine: Engine;
let requests: string[];

/** Export the sample deck, with a step and a transition, and open the file from disk. */
test.beforeEach(async ({ context, page }) => {
  engine = await Engine.start();
  editSlide(engine.root, 's-why', (html) =>
    withAttr(
      'e-body',
      'data-step="1"',
    )(html).replace('<section ', '<section data-transition="push 400" '),
  );
  const deck = { path: 'sample.deck' };
  await engine.tool('skip_slide', { ...deck, slide: 's-hours' });
  const out = await engine.tool<{ file: string }>('export', { ...deck, format: 'html' });
  requests = [];
  context.on('request', (r) => requests.push(r.url()));
  await page.goto(pathToFileURL(join(engine.root, out.file)).href);
});
test.afterEach(() => engine.stop());

const said = (page: Page) => page.locator('#live');
const waiting = (page: Page) => page.locator('.slide.on [data-id].wait');

test('the HTML file presents from disk with its transitions and steps, and fetches nothing', async ({
  page,
}) => {
  await expect(said(page)).toContainText('Slide 1 of 6');
  await page.keyboard.press('ArrowRight');
  await expect(said(page)).toContainText('Slide 2 of 6');
  await expect(page.locator('.slide.left')).toHaveCSS('animation-name', 'out');
  await expect(page.locator('.slide.left')).toHaveCount(0);
  await expect(waiting(page)).toHaveCSS('opacity', '0');
  await page.keyboard.press('ArrowRight');
  await expect(said(page)).toContainText('Slide 2 of 6');
  await expect(waiting(page)).toHaveCount(0);
  await page.keyboard.press('b');
  await expect(page.locator('.blank')).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('.blank')).toBeHidden();
  await expect(said(page)).toContainText('Slide 2 of 6');
  await page.keyboard.press('ArrowRight');
  await expect(said(page)).toContainText('Slide 3 of 6');
  // Back onto a slide shows all of it.
  await page.keyboard.press('ArrowLeft');
  await expect(waiting(page)).toHaveCount(0);
  // What was on a slide stays on it while it goes.
  await page.keyboard.press('Home');
  await expect(page.locator('.slide.left')).toHaveCount(1);
  await expect(page.locator('.slide.left .wait')).toHaveCount(0);
  await page.keyboard.type('6');
  await page.keyboard.press('Enter');
  await expect(said(page)).toContainText('Slide 6 of 6');
  expect(requests.filter((url) => !/^(file|data):/.test(url))).toEqual([]);
});

test('its presenter view opens beside it and keeps in step', async ({ page }) => {
  await page.keyboard.press('ArrowRight');
  const popup = page.waitForEvent('popup');
  await page.keyboard.press('s');
  const view = await popup;
  const count = view.locator('.pv-count');
  await expect(count).toHaveText('Slide 2 of 6, step 0 of 1');
  const notes = readFileSync(join(engine.root, 'sample.deck/notes/s-why.md'), 'utf8');
  await expect(view.locator('.pv-notes')).toContainText(notes.trim().split(/\W/)[0]!);
  await expect(view.locator('.pv-now .wait')).toHaveCount(1);
  await view.keyboard.press('PageDown');
  await expect(waiting(page)).toHaveCount(0);
  await page.keyboard.press('ArrowRight');
  await expect(count).toHaveText('Slide 3 of 6');
  await expect(view.locator('.pv-next svg')).toHaveCount(1);

  await view.getByRole('button', { name: 'Pause' }).click();
  await expect(view.getByRole('button', { name: 'Resume' })).toBeVisible();
  await view.getByRole('button', { name: 'Restart timer' }).click();
  await expect(view.locator('.pv-clock')).toHaveText('00:00');
  // Loaded again, it picks up where the talk is.
  await view.reload();
  await expect(view.getByRole('button', { name: 'Resume' })).toBeVisible();
  await expect(count).toHaveText('Slide 3 of 6');
});

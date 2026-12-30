import { expect, test } from '@playwright/test';
import { barProblems } from '../../vendor/canvas-design/plugin/bar-check.mjs';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

const path = 'sample.deck';

test('the Claude and Review menus set how changes land and where the deck stands', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.goto(link);
  const read = () => engine.tool<{ mode?: string; review?: string }>('read_deck', { path });

  await page.getByRole('button', { name: /^AI/ }).click();
  await page.getByRole('menuitemradio', { name: /^Always suggest/ }).click();
  await expect.poll(async () => (await read()).mode).toBe('suggest');

  const more = page.getByRole('button', { name: 'More for the review' });
  await more.click();
  await page.getByRole('menuitemradio', { name: 'Approved' }).click();
  await expect.poll(async () => (await read()).review).toBe('approved');
  await expect(page.locator('.dc-bar-state')).toHaveText('Approved');
  await more.click();
  await page.getByRole('menuitemradio', { name: 'In review' }).click();
  await expect.poll(async () => (await read()).review).toBe('inReview');
});

test('the shared keys go to a suggestion and accept it, and Review goes there too', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await engine.tool('set_mode', { path, mode: 'suggest' });
  type Read = { slide: { elements: { id: string; zone?: string }[] } };
  const { slide } = await engine.tool<Read>('read_slide', { path, slide: 1 });
  const title = slide.elements.find((e) => e.zone === 'title')!;
  const text = 'Fix intake first';
  await engine.tool('edit_slide', {
    path,
    slide: 1,
    set: [{ ...title, text }],
    reason: 'It says the point.',
  });
  await page.goto(link);
  const review = page.getByRole('button', { name: /^Review 1/ });
  await expect(review).toBeVisible();
  await review.click();
  await page.keyboard.press('Control+Alt+Enter');
  await expect(page.getByRole('button', { name: 'Review', exact: true })).toBeVisible();
  const now = await engine.tool<Read>('read_slide', { path, slide: 1 });
  expect(JSON.stringify(now.slide)).toContain(text);
});

test('the bar is the one that every canvas has', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.goto(link);
  expect(await barProblems(page, { own: ['Storyline'], presents: true })).toEqual([]);
});

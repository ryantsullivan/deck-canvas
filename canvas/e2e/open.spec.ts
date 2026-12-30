import { expect, test } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { editSlide, readSlide } from './files';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('a deck opens with every slide drawn, and Claude’s edits arrive live', async ({ page }) => {
  const opened = await engine.tool<{ link: string; slides: { id: string }[] }>('open_deck', {
    path: 'sample.deck',
  });
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => {
    if (m.type() === 'error') errors.push(m.text());
  });
  await page.goto(opened.link);

  const thumbs = page.locator('.dk-thumb');
  await expect(thumbs).toHaveCount(opened.slides.length);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await expect(page.locator('.dc-connection')).toHaveText('Saved');
  await expect(page.getByText('Slide 1 of 7')).toBeVisible();

  // Another slide, chosen in the filmstrip.
  await thumbs.nth(2).click();
  await expect(page.getByText('Slide 3 of 7')).toBeVisible();
  const third = opened.slides[2]!.id;
  await expect(page.locator(`.dk-stage [data-slide="${third}"] svg`)).toBeVisible();

  // Claude retitles the slide; the page redraws it without a reload.
  const read = await engine.tool<{ slide: { elements: { id: string; zone?: string }[] } }>(
    'read_slide',
    { path: 'sample.deck', slide: third },
  );
  const title = read.slide.elements.find((e) => e.zone === 'title')!;
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: third,
    mode: 'direct',
    set: [{ ...title, text: 'A title written while you watch' }],
  });
  await expect(page.locator('.dk-stage svg')).toContainText('A title written while you watch');
  expect(errors).toEqual([]);

  // The engine stops: the page keeps the deck on screen and says so calmly.
  engine.crash();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await expect(page.getByText('The canvas has stopped.')).toBeVisible();
  // A link off the page would lead to the browser's own error, so it stays.
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page.getByText('The other files open then too.')).toBeVisible();
  await expect(page.locator('.dk-stage svg')).toContainText('A title written while you watch');

  // Meanwhile a slide changes on disk, as a git pull would change it.
  editSlide(engine.root, third, (html) =>
    html.replace(/(<h1 [^>]*>).*(<\/h1>)/, '$1Changed while it was away$2'),
  );

  // A new engine for the project: the page finds it by itself, with the newest deck.
  engine = await Engine.in(engine.root);
  await expect(page.locator('.dc-connection')).toHaveText('Saved', { timeout: 15_000 });
  await expect(page.getByText('The canvas has stopped.')).toHaveCount(0);
  await expect(page.locator('.dk-stage svg')).toContainText('Changed while it was away');
  await expect(page.getByText('Slide 3 of 7')).toBeVisible();
  // It can be edited again, and the edit is saved.
  await page.locator('.dk-stage g[data-id]').first().dblclick({ force: true });
  await page.getByRole('textbox', { name: 'Text' }).fill('Edited after it came back');
  await page.keyboard.press('Enter');
  await expect.poll(() => readSlide(engine.root, third)).toContain('Edited after it came back');
});

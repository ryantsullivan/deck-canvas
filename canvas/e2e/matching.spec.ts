import { expect, test } from '@playwright/test';
import { matching } from '../../vendor/canvas-design/src/matching';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('the command menu finds what is typed, by whole words', async ({ page }) => {
  const present = ['play', 'full screen', 'slideshow', 'talk', 'notes', 'timer'];
  expect(matching('Present from the start', 'storyline', present)).toBe(0);
  expect(matching('Present from the start', 'theme', present)).toBe(0);
  expect(matching('Speaker notes', 'notes', ['talk'])).toBeGreaterThan(
    matching('Present from this slide', 'notes', present),
  );
  expect(matching('New slide', 'new sl')).toBeGreaterThan(0);
  expect(matching('Zoom to 100%', '100')).toBeGreaterThan(0);
  expect(matching('Speaker notes', 'the')).toBe(0);
  expect(matching('Undo', '?')).toBe(0);
  for (const typed of ['undo ai', 'undo ais', "undo ai's"])
    expect(matching('Undo the AI’s last change', typed)).toBeGreaterThan(0.5);
  expect(matching('Text', 'textbox', ['words', 'box'])).toBeGreaterThan(0);
  expect(matching('Zoom to fit', 'zoom to')).toBeGreaterThan(matching('Zoom in', 'zoom to'));

  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage svg').first()).toBeVisible();
  for (const [typed, found] of [
    ['storyline', 'Storyline'],
    ['notes', 'Speaker notes'],
    ['ask', 'Ask AI'],
    ['the next slide', 'Next slide'],
    ['fullscreen', 'Present'],
    ['present', 'Present from this slide'],
  ]) {
    await page.keyboard.press('Control+k');
    await page.keyboard.type(typed!);
    await expect(page.locator('.dc-command-item[data-selected="true"]')).toContainText(found!);
    await page.keyboard.press('Escape');
  }
});

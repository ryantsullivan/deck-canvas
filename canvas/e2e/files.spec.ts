import { expect, test, type Page } from '@playwright/test';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

async function openDeck(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
}
const card = (page: Page, name: string) =>
  page.getByRole('link', { name: new RegExp(`^${name}, \\d+ slides?`) });

test('the page of all files lists, makes, renames, copies and deletes decks', async ({ page }) => {
  await openDeck(page);
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page.getByRole('heading', { name: 'All files' })).toBeVisible();
  const sample = card(page, 'Faster claims at Larkspur Mutual');
  await expect(sample).toHaveAccessibleName(/7 slides/);
  const cover = sample.locator('img');
  await expect.poll(() => cover.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(640);

  await sample.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Rename' }).click();
  await expect(page.getByRole('main').locator('input:focus')).toHaveValue(/^Faster claims/);
  await page.keyboard.type('Claims in a day');
  await page.keyboard.press('Enter');
  const renamed = card(page, 'Claims in a day');
  await expect(renamed).toBeVisible();
  const file = join(engine.root, 'sample.deck/deck.json');
  expect(JSON.parse(readFileSync(file, 'utf8')).title).toBe('Claims in a day');

  await renamed.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Duplicate' }).click();
  await expect(card(page, 'Claims in a day copy')).toBeVisible();
  expect(existsSync(join(engine.root, 'claims-in-a-day-copy.deck/deck.json'))).toBe(true);

  await renamed.focus();
  await page.keyboard.press('Delete');
  await expect(renamed).toHaveCount(0);
  expect(existsSync(file)).toBe(false);
  await page.getByRole('button', { name: 'Undo' }).first().click();
  await expect(renamed).toBeVisible();
  expect(existsSync(file)).toBe(true);

  await page.getByRole('textbox', { name: 'Title of a new deck' }).fill('Quarterly review');
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-stage .dk-slide')).toContainText('Quarterly review');
  expect(existsSync(join(engine.root, 'quarterly-review.deck/deck.json'))).toBe(true);
});

test('words on a slide are found in the command menu, and lead to that slide', async ({ page }) => {
  await openDeck(page);
  await page.keyboard.press('Control+k');
  await page.keyboard.type('once both queues share');
  const found = page.getByRole('option', { name: /slide 3/i });
  await expect(found).toBeVisible();
  await found.click();
  await expect(page.getByText('Slide 3 of 7')).toBeVisible();
  // The address does not hold on to the place: loading again stays where the person went since.
  expect(new URL(page.url()).searchParams.has('at')).toBe(false);
  await page.locator('.dk-thumb').nth(4).click();
  await page.reload();
  await expect(page.getByText('Slide 5 of 7')).toBeVisible();
});

test('a link to a slide that is gone opens the deck at its start', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(`${link}&at=s-gone`);
  await expect(page.getByText('Slide 1 of 7')).toBeVisible();
});

test('a damaged deck says so on the page of all files', async ({ page }) => {
  await openDeck(page);
  await engine.tool('new_deck', { path: 'plan.deck', title: 'The plan' });
  writeFileSync(join(engine.root, 'plan.deck/deck.json'), '{');
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page.getByText(/Part of it is damaged/)).toBeVisible();
});

test('the address without a deck leads to all files, showing the decks', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  const bare = new URL(link);
  bare.searchParams.delete('deck');
  await page.goto(bare.href);
  await expect(page).toHaveURL(/\/k\/home\/\?.*kind=deck/);
  await expect(card(page, 'Faster claims at Larkspur Mutual')).toBeVisible();
});

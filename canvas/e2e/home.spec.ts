import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { cpSync, existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';

let engine: Engine;
// The canvas's own list, which it shows where the engine is too old for the page of all files.
test.beforeEach(async ({ page }) => {
  engine = await Engine.start();
  await page.route('**/api/home/where', (route) => route.fulfill({ json: {} }));
});
test.afterEach(() => engine.stop());

test('all decks are behind the name of the project’s decks, and a title begins a new one', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page).toHaveTitle('Faster claims at Larkspur Mutual');
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page).toHaveTitle('Decks');
  const sample = page.getByRole('link', { name: /^Faster claims at Larkspur Mutual/ });
  await expect(sample).toHaveAccessibleName(/7 slides, changed/);
  const cover = sample.locator('img');
  await expect.poll(() => cover.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(640);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map((v) => v.id)).toEqual([]);

  // Without a title the field asks for one.
  const title = page.getByRole('textbox', { name: 'Title of a new deck' });
  await page.getByRole('button', { name: 'New deck' }).click();
  await expect(title).toBeFocused();
  await title.fill('Quarterly review');
  await title.press('Enter');
  await expect(page.locator('.dk-stage .dk-slide')).toContainText('Quarterly review');
  // Its cover asks for a subtitle.
  await expect(page.locator('.dk-stage g[data-id="e-lede"]')).toContainText('Subtitle');
  const { decks } = await engine.tool<{ decks: string[] }>('list_decks', {});
  expect(decks).toEqual(['quarterly-review.deck', 'sample.deck']);
  await page.getByRole('link', { name: 'All files' }).click();
  await sample.click();
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
});

test('a deck that cannot be read is still listed, and no decks say how to begin', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page.getByRole('listitem')).toHaveCount(1);
  const sound = readFileSync(join(engine.root, 'sample.deck/deck.json'), 'utf8');
  writeFileSync(join(engine.root, 'sample.deck/deck.json'), '{');
  await page.reload();
  await expect(page.getByText(/^This deck cannot be opened\. Part of it is damaged/)).toBeVisible();
  await expect(page.getByText('JSON')).toHaveCount(0);
  await expect(page.getByRole('listitem').getByRole('link')).toHaveCount(0);
  // Its link says the same, with what to tell Claude, and opens the deck once it is mended.
  cpSync(join(engine.root, 'sample.deck'), join(engine.root, 'broken.deck'), { recursive: true });
  await page.goto(link.replace('sample.deck', 'broken.deck'));
  await expect(page.getByRole('heading', { name: 'This deck cannot be opened.' })).toBeVisible();
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.getByRole('button', { name: 'Copy a message for the AI' }).click();
  await expect(page.getByText('Copied.')).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/broken\.deck.*JSON/);
  writeFileSync(join(engine.root, 'broken.deck/deck.json'), sound);
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
  await page.getByRole('link', { name: 'All files' }).click();
  for (const deck of ['sample.deck', 'broken.deck'])
    rmSync(join(engine.root, deck), { recursive: true });
  await page.reload();
  await expect(page.getByText('There are no decks in this project yet.')).toBeVisible();
});

test('a link to a deck that is not there says so, and leads to all decks', async ({ page }) => {
  const errors: string[] = [];
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  const { link } = await engine.tool<{ link: string }>('new_deck', {
    path: 'plan.deck',
    title: 'The plan',
  });
  await page.goto(link.replace('plan.deck', 'old-plan.deck'));
  await expect(page.getByRole('heading', { name: 'This deck is not here.' })).toBeVisible();
  await expect(page.getByText('It may have been renamed, moved or deleted.')).toBeVisible();
  await page.waitForTimeout(500);
  expect(errors).toEqual([]);
  // It goes on saying so while the canvas does not answer.
  await page.route('**/api/deck/there*', (route) => route.abort());
  await page.waitForRequest('**/api/deck/there*');
  await page.waitForTimeout(300);
  await expect(page.getByRole('heading', { name: 'This deck is not here.' })).toBeVisible();
  await page.unroute('**/api/deck/there*');
  await page.getByRole('link', { name: 'All files' }).click();
  await expect(page.getByRole('listitem').filter({ hasText: 'The plan' })).toBeVisible();
});

test('a deck is renamed, duplicated and deleted from its menu, and Undo brings it back', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
  await page.getByRole('link', { name: 'All files' }).click();
  const deck = (name: string) => page.getByRole('link', { name: new RegExp(`^${name}, 7 slides`) });
  await deck('Faster claims at Larkspur Mutual').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Rename' }).click();
  await expect(page.getByRole('textbox', { name: 'Title of the deck' })).toBeFocused();
  await page.keyboard.type('Claims in a day');
  await page.keyboard.press('Enter');
  await expect(deck('Claims in a day')).toBeFocused();
  const file = () => JSON.parse(readFileSync(join(engine.root, 'sample.deck/deck.json'), 'utf8'));
  expect(file().title).toBe('Claims in a day');

  await deck('Claims in a day').hover();
  await page.getByRole('button', { name: 'More for Claims in a day' }).click();
  await page.getByRole('menuitem', { name: 'Duplicate' }).click();
  await expect(deck('Claims in a day copy')).toBeFocused();
  expect(existsSync(join(engine.root, 'sample-copy.deck/deck.json'))).toBe(true);

  // The engine has it open since it was shown, and still lets it go.
  await deck('Claims in a day').focus();
  await page.keyboard.press('Delete');
  await expect(page.getByText('“Claims in a day” was deleted.')).toBeVisible();
  await expect(deck('Claims in a day')).toHaveCount(0);
  await expect(deck('Claims in a day copy')).toBeFocused();
  expect(existsSync(join(engine.root, 'sample.deck'))).toBe(false);
  const other = await page.context().newPage();
  await other.goto(link);
  await expect(other.getByRole('heading', { name: 'This deck is not here.' })).toBeVisible();

  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(deck('Claims in a day')).toBeFocused();
  await expect(other.locator('.dk-thumb')).toHaveCount(7);
  // While it is open elsewhere it stays.
  await page.keyboard.press('Delete');
  await expect(page.getByRole('alert')).toHaveText(
    'The deck was not deleted. It is open in another tab. Close it there first.',
  );
  expect(file().slides).toHaveLength(7);
});

test('with no decks the keys are in the title of the first', async ({ page }) => {
  rmSync(join(engine.root, 'sample.deck'), { recursive: true });
  const { link } = await engine.tool<{ link: string }>('new_deck', { path: 'a.deck', title: 'A' });
  await page.goto(link);
  await expect(page.locator('.dk-thumb')).toHaveCount(1);
  await page.getByRole('link', { name: 'All files' }).click();
  await page.getByRole('link', { name: /^A, 1 slide/ }).focus();
  await page.keyboard.press('Delete');
  const title = page.getByRole('textbox', { name: 'Title of a new deck' });
  await expect(title).toBeFocused();
  await page.keyboard.type('The plan');
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-stage .dk-slide')).toContainText('The plan');
});

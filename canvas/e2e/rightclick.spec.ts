import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async ({ context }) => {
  engine = await Engine.start();
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
});
test.afterEach(() => engine.stop());

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-catch')).toHaveAttribute(
    'aria-label',
    new RegExp(`Slide ${n} of`),
  );
}

/** Press an element on the slide. */
const press = (page: Page, id: string, how: { button?: 'right'; modifiers?: 'Shift'[] } = {}) =>
  page
    .locator(`.dk-stage g[data-id="${id}"]`)
    .first()
    .click({ force: true, ...how });

const choose = async (page: Page, name: string) => {
  await page.getByRole('menuitem', { name }).click();
  await expect(page.getByRole('menu')).toHaveCount(0);
};

test('the cells of a chart have a menu for the cell, its row and its column', async ({ page }) => {
  await open(page, 3);
  await press(page, 'e-chart', { button: 'right' });
  await choose(page, 'Edit data');
  const cell = (row: number, column: number) =>
    page.getByRole('textbox', { name: new RegExp(`^Row ${row}, column ${column}`) });
  await cell(2, 1).click({ button: 'right' });
  const menu = page.getByRole('menu', { name: 'This cell' });
  // The first column names the rows, so it stays.
  await expect(menu.getByRole('menuitem', { name: 'Delete column' })).toBeDisabled();
  await choose(page, 'Copy');
  await expect(cell(2, 1)).toBeFocused();
  const first = await cell(2, 1).inputValue();

  await cell(2, 1).click({ button: 'right' });
  await choose(page, 'Add row above');
  await expect(cell(2, 1)).toHaveValue('');
  await expect(cell(3, 1)).toHaveValue(first);
  await expect(cell(2, 1)).toBeFocused();
  await cell(2, 1).click({ button: 'right' });
  await choose(page, 'Paste');
  await expect(cell(2, 1)).toHaveValue(first);
  await cell(2, 1).click({ button: 'right' });
  await choose(page, 'Delete row');
  await expect(cell(2, 1)).toHaveValue(first);
  await expect(cell(3, 1)).not.toHaveValue(first);

  // Only the words picked in a cell are cut.
  await cell(2, 1).focus();
  await cell(2, 1).evaluate((c: HTMLTextAreaElement) => c.setSelectionRange(0, 1));
  await page.keyboard.press('Shift+F10');
  await choose(page, 'Cut');
  await expect(cell(2, 1)).toHaveValue(first.slice(1));
});

test('a comment, words on the slide and the page around them have menus of their own', async ({
  page,
}) => {
  await open(page, 5);
  // Around everything.
  await page.locator('.dk-comments-empty:visible').click({ button: 'right' });
  await expect(page.getByRole('menu', { name: 'This page' })).toBeVisible();
  await choose(page, 'Comment');
  await page.getByRole('textbox', { name: 'Comment' }).fill('Is this the final order?');
  await page.keyboard.press('Control+Enter');

  const thread = page.locator('[data-thread]');
  await thread.getByText('Is this the final order?').click({ button: 'right' });
  await choose(page, 'Reply');
  await expect(thread.getByRole('textbox', { name: 'Reply' })).toBeFocused();
  // A field keeps the browser's menu.
  await thread.getByRole('textbox', { name: 'Reply' }).click({ button: 'right' });
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await thread.getByText('Is this the final order?').click({ button: 'right' });
  await choose(page, 'Copy text');
  await expect
    .poll(() => page.evaluate(() => navigator.clipboard.readText()))
    .toBe('Is this the final order?');
  await thread.getByText('Is this the final order?').click({ button: 'right' });
  await choose(page, 'Resolve');
  await expect(thread).toHaveAttribute('data-status', 'resolved');

  // Words on the slide open for typing, and then have the browser's menu.
  await press(page, 'e-a', { button: 'right' });
  await choose(page, 'Edit text');
  const words = page.getByRole('textbox', { name: 'Text' });
  await expect(words).toBeFocused();
  await words.click({ button: 'right' });
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(words).toBeFocused();
});

test('several things have one menu, and so does a title in the storyline', async ({ page }) => {
  await open(page, 5);
  await press(page, 'e-a');
  await press(page, 'e-b', { modifiers: ['Shift'] });
  await press(page, 'e-b', { button: 'right' });
  const menu = page.getByRole('menu', { name: 'What is selected' });
  await expect(menu.getByRole('menuitem', { name: 'Group' })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Edit text' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(page.locator('.dk-selection')).not.toHaveCount(0);

  // Escape closes the menu alone, also when it comes before the menu has the keys.
  await press(page, 'e-b', { button: 'right' });
  await expect(menu).toBeVisible();
  await page.locator('.dk-catch').evaluate((keys) => {
    const escape = { key: 'Escape', bubbles: true, cancelable: true };
    keys.dispatchEvent(new KeyboardEvent('keydown', escape));
  });
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(page.locator('.dk-selection')).toHaveCount(2);

  // From the keyboard it is about both as well.
  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Shift+F10');
  await expect(menu.getByRole('menuitem', { name: 'Group' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect(page.locator('.dk-selection')).toHaveCount(2);

  await page.keyboard.press('Alt+s');
  await page.locator('.dk-story-n').nth(1).click({ button: 'right' });
  await expect(page.getByRole('menu', { name: 'Slide 2' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('textbox', { name: 'Title of slide 2' })).toBeFocused();
});

test('beside the titles of the storyline the page has its menu', async ({ page }) => {
  await open(page, 1);
  await page.keyboard.press('Alt+s');
  await expect(page.locator('.dk-editor')).toHaveCount(0);
  const stage = (await page.locator('.dk-stage').boundingBox())!;
  await page
    .locator('.dk-stage')
    .click({ button: 'right', position: { x: 40, y: stage.height - 20 } });
  await expect(page.getByRole('menu', { name: 'This page' })).toBeVisible();
});

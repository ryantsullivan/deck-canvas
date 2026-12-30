import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('the command menu finds and runs any action, and each one has a key', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-filmstrip .dk-thumb')).toHaveCount(7);

  await page.keyboard.press('Control+k');
  const menu = page.getByRole('dialog', { name: 'Command menu' });
  await expect(menu).toBeVisible();
  const options = menu.getByRole('option');
  const count = await options.count();
  expect(count).toBeGreaterThan(10);
  const keys = await menu.locator('.dc-kbd').evaluateAll((all) => all.map((k) => k.ariaLabel));
  expect(keys).toHaveLength(count);
  expect(new Set(keys).size).toBe(count);

  await page.keyboard.type('next slide');
  await page.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(page.locator('.dk-thumb').nth(1)).toHaveAttribute('aria-current', 'true');

  // The keys work wherever focus is, but not in a field, where they are the field's own.
  await page.keyboard.press('PageDown');
  await expect(page.locator('.dk-thumb').nth(2)).toHaveAttribute('aria-current', 'true');
  await page.getByRole('button', { name: 'Comment', exact: true }).click();
  await page.getByRole('textbox').first().click();
  await page.keyboard.press('PageUp');
  await expect(page.locator('.dk-thumb').nth(2)).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Control+k');
  await expect(menu).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  // Focus goes back to where it was.
  await expect(page.getByRole('textbox').first()).toBeFocused();
});

test('the command menu finds what has no key: kinds of chart, fields and a new deck', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(2).click();
  await expect(page.locator('.dk-stage g[data-id="e-chart"]').first()).toBeVisible();
  const best = page.locator('.dc-command-item[data-selected="true"]');
  const find = async (typed: string) => {
    await page.keyboard.press('Control+k');
    await page.keyboard.type(typed);
  };
  for (const typed of ['pie', 'waterfall', 'transition', 'new deck', 'bubble']) {
    await find(typed);
    await expect(best).toContainText(new RegExp(typed, 'i'));
    await page.keyboard.press('Escape');
  }
  // There, for something to be picked first.
  await find('background');
  await expect(page.getByRole('option', { name: 'Fill color' })).toBeDisabled();
  await page.keyboard.press('Escape');
  const panel = page.getByRole('region', { name: 'Properties' });
  // The one chart on the slide is meant.
  await find('units');
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('textbox', { name: 'Units' })).toBeFocused();
  await page.keyboard.press('Escape');
  await find('sort');
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('combobox', { name: 'Sort' })).toBeFocused();
  // With the chart picked, a kind changes it.
  await find('pie');
  await expect(best).toHaveText('Change the chart to pie');
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('button', { name: 'Chart, Pie' })).toBeVisible();
  // With nothing picked, it is a new one.
  await page.locator('.dk-thumb').nth(1).click();
  await find('scatter');
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('button', { name: 'Chart, Scatter' })).toBeVisible();
  await expect(page.locator('.dk-stage .dk-slide circle')).toHaveCount(3);
  await find('new deck');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/untitled-deck/i);
});

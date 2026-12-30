import { expect, test } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

test('a cited fact is typed once and every slide follows the file', async ({ page }) => {
  const write = (value: number) =>
    writeFileSync(
      join(engine.root, 'sample.deck/facts.json'),
      JSON.stringify({ hours_saved: { value, unit: 'hours' } }),
    );
  write(1900);
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const title = page.locator('.dk-stage g[data-id="e-title"]').first();
  await title.dblclick({ force: true });
  const editor = page.getByRole('textbox', { name: 'Text' });
  await editor.fill('We free {{fact:hours_saved}} a month');
  await editor.press('Enter');
  await expect(title.locator('.dk-fact')).toHaveText('1,900 hours');
  await expect(title.locator('.dk-fact')).toHaveCSS('text-decoration-line', 'underline');
  // Read aloud it is the number too.
  await expect(page.locator('.dk-thumb').first()).toHaveAccessibleName(
    /We free 1,900 hours a month/,
  );
  // The small slides beside it show the number without the mark.
  const small = page.locator('.dk-filmstrip .dk-fact').first();
  await expect(small).toHaveText('1,900 hours');
  await expect(small).toHaveCSS('text-decoration-line', 'none');
  write(2100);
  await expect(title.locator('.dk-fact')).toHaveText('2,100 hours');
  await expect(small).toHaveText('2,100 hours');
});

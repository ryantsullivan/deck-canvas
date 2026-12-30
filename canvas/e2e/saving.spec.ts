import { expect, test } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { slideFile } from './files';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('the page says when an edit is not on disk yet, and when it is', async ({ page }) => {
  const opened = await engine.tool<{ link: string; slides: { id: string }[] }>('open_deck', {
    path: 'sample.deck',
  });
  const file = (n: number) => slideFile(engine.root, opened.slides[n]!.id);
  await page.goto(opened.link);
  const pill = page.locator('.dc-connection');
  await expect(pill).toHaveText('Saved');

  const retitle = async (text: string) => {
    await page.locator('.dk-stage g[data-id]').first().dblclick({ force: true });
    await page.getByRole('textbox', { name: 'Text' }).fill(text);
    await page.keyboard.press('Enter');
  };
  await retitle('Saved at once');
  await expect(pill).toHaveText('Saving');
  await expect(pill).toHaveText('Saved');
  expect(readFileSync(file(0), 'utf8')).toContain('Saved at once');

  // A merge leaves another slide's file unreadable, so the engine holds the next save back.
  const good = readFileSync(file(3), 'utf8');
  writeFileSync(file(3), `<<<<<<< ours\n${good}`);
  await retitle('Held back for now');
  await expect(pill).toHaveText('Saving');
  await expect(page.getByText('Your last changes are not saved yet')).toBeVisible({
    timeout: 8_000,
  });
  expect(readFileSync(file(0), 'utf8')).toContain('Saved at once');
  // A page opened now says so too.
  await page.reload();
  await expect(page.locator('.dk-stage svg')).toContainText('Held back for now');
  await expect(pill).toHaveText('Saving');

  // Once the file is mended, the edit goes to disk and the page says so.
  writeFileSync(file(3), good);
  await expect(pill).toHaveText('Saved', { timeout: 15_000 });
  await expect(page.getByText('Your last changes are not saved yet')).toHaveCount(0);
  expect(readFileSync(file(0), 'utf8')).toContain('Held back for now');
});

test('the page does not say saved while a field holds something that is not', async ({ page }) => {
  const opened = await engine.tool<{ link: string; slides: { id: string }[] }>('open_deck', {
    path: 'sample.deck',
  });
  await page.goto(opened.link.replace(/\/$/, ''));
  const pill = page.locator('.dc-connection');
  await expect(pill).toHaveText('Saved');
  const title = page.getByRole('textbox', { name: 'Deck title' });
  const was = await title.inputValue();
  await title.fill('Another title');
  await expect(pill).toHaveText('Saving');
  await page.waitForTimeout(2_000);
  await expect(pill).toHaveText('Saving');
  await page.keyboard.press('Escape');
  await expect(title).toHaveValue(was);
  await expect(pill).toHaveText('Saved');
  await title.fill('Another title');
  await page.keyboard.press('Enter');
  await expect(pill).toHaveText('Saved');
  expect(readFileSync(join(engine.root, 'sample.deck/deck.json'), 'utf8')).toContain(
    'Another title',
  );
});

test('the page never says saved while words typed on the slide or beside it are not', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const pill = page.locator('.dc-connection');
  await expect(pill).toHaveText('Saved');
  /** What the page says as the letter is there, before any time has gone by. */
  const said = () =>
    page.evaluate(
      () =>
        new Promise((done) =>
          requestAnimationFrame(() =>
            requestAnimationFrame(() =>
              done(document.querySelector('.dc-connection')!.textContent),
            ),
          ),
        ),
    );
  await page.locator('.dk-stage g[data-id]').first().dblclick({ force: true });
  await expect(page.locator('.dk-typing')).toBeFocused();
  await page.keyboard.press('x');
  expect(await said()).toContain('Saving');
  await expect(pill).toHaveText('Saved');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Add notes' }).click();
  await expect(page.locator('.dk-notes-field')).toBeFocused();
  await page.keyboard.press('x');
  expect(await said()).toContain('Saving');
  await expect(pill).toHaveText('Saved');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Alt+s');
  await page.getByRole('textbox', { name: /slide 2/i }).focus();
  await page.keyboard.press('x');
  expect(await said()).toContain('Saving');
  await expect(pill).toHaveText('Saved');
});

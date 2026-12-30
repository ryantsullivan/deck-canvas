import { expect, test, type WebSocketRoute } from '@playwright/test';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { together } from '../src/words';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const deck = { path: 'sample.deck' };

test('notes two people change at once keep what both wrote', () => {
  const from = 'Open with the wait. Then stop.';
  expect(together(from, 'Open with nine days. Then stop.', `${from} Thank them.`)).toBe(
    'Open with nine days. Then stop. Thank them.',
  );
  expect(together(from, from, 'Theirs')).toBe('Theirs');
  expect(together('Open ', 'Open with', 'Open')).toBe('Open with');
  expect(together(from, 'Mine', from)).toBe('Mine');
  expect(together('', 'Smile', 'A whole script.\n')).toBe('A whole script.\n\nSmile');
  expect(together('nine days', 'nine weeks', 'ten days')).toBe('ten weeks');
  expect(together('A\nnine days', 'A\nnine weeks', 'B')).toBe('B\n\nnine weeks');
  expect(together('A', 'A\n\nB', 'A C')).toBe('A C\n\nB');
  expect(together(from, '', 'A new script')).toBe('A new script');
});

test('speaker notes are typed under the slide and saved beside it, never on it', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', deck);
  await page.goto(link);
  const file = (slide: string) => join(engine.root, `sample.deck/notes/${slide}.md`);
  const field = page.getByRole('textbox', { name: 'Speaker notes' });
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await expect(field).toHaveCount(0);

  // The cover has none yet.
  await page.getByRole('button', { name: 'Add notes' }).click();
  await expect(field).toBeFocused();
  await page.keyboard.type('Open with ');
  await expect.poll(() => existsSync(file('s-cover'))).toBe(true);
  // A pause saves, and takes nothing from the field.
  await expect(field).toHaveValue('Open with ');
  await page.keyboard.type('the wait.');
  // Claude reads them after a short pause, with the person still in the field.
  await expect
    .poll(() => existsSync(file('s-cover')) && readFileSync(file('s-cover'), 'utf8'))
    .toBe('Open with the wait.\n');
  await expect(field).toBeFocused();
  await expect(page.locator('.dk-stage .dk-slide')).not.toContainText('Open with');

  // What is typed as another slide opens stays with its own.
  await field.press('End');
  await page.keyboard.type(' Then stop.');
  await page.locator('.dk-thumb').nth(1).click();
  await expect(field).toHaveValue(readFileSync(file('s-why'), 'utf8').trimEnd());
  await expect
    .poll(() => readFileSync(file('s-cover'), 'utf8'))
    .toBe('Open with the wait. Then stop.\n');

  // Claude's words and the person's, written at the same time, both stay.
  await field.press('Control+Home');
  await page.keyboard.type('Smile. ');
  const before = readFileSync(file('s-why'), 'utf8').trimEnd();
  await engine.tool('set_notes', { ...deck, slide: 's-why', notes: `${before} Pause.` });
  await expect.poll(() => readFileSync(file('s-why'), 'utf8')).toBe(`Smile. ${before} Pause.\n`);
  await expect(field).toHaveValue(`Smile. ${before} Pause.`);
  // The cursor is still where the person was typing.
  await page.keyboard.type('Breathe. ');
  await expect(field).toHaveValue(`Smile. Breathe. ${before} Pause.`);

  await expect.poll(() => readFileSync(file('s-why'), 'utf8')).toContain('Breathe.');

  // Claude's notes show as they arrive; emptied, the file goes.
  await engine.tool('set_notes', { ...deck, slide: 's-why', notes: 'Say nine days first.' });
  await expect(field).toHaveValue('Say nine days first.');
  await field.fill('');
  await field.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect.poll(() => existsSync(file('s-why'))).toBe(false);
  await expect(page.getByRole('button', { name: 'Add notes' })).toBeVisible();
  await page.keyboard.press('Control+z');
  await expect(field).toHaveValue('Say nine days first.');
  await page.keyboard.press('Alt+Shift+n');
  await expect(field).toHaveCount(0);
});

test('notes typed while the connection is down are saved once it is back', async ({ page }) => {
  let down = false;
  const open: WebSocketRoute[] = [];
  await page.routeWebSocket(/\/ws/, (socket) => {
    if (down) return void socket.close();
    socket.connectToServer();
    open.push(socket);
  });
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { link } = await engine.tool<{ link: string }>('open_deck', deck);
  await page.goto(link);
  await page.getByRole('button', { name: 'Add notes' }).click();
  const field = page.getByRole('textbox', { name: 'Speaker notes' });
  await expect(field).toBeFocused();
  down = true;
  for (const socket of open) await socket.close();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await page.keyboard.type('Said offline.');
  await page.locator('.dk-thumb').nth(1).click();
  await page.locator('.dk-thumb').nth(0).click();
  await expect(field).toHaveValue('Said offline.');
  const file = join(engine.root, 'sample.deck/notes/s-cover.md');
  expect(existsSync(file)).toBe(false);
  down = false;
  await expect
    .poll(() => existsSync(file) && readFileSync(file, 'utf8'), { timeout: 10_000 })
    .toBe('Said offline.\n');
  expect(errors).toEqual([]);
});

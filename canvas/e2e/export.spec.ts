import { expect, test, type Page } from '@playwright/test';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { inWords } from '../src/aloud';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async ({ page }) => {
  engine = await Engine.start();
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
});
test.afterEach(() => engine.stop());

const card = (page: Page) => page.getByRole('region', { name: 'Export' });

test('the menu exports the deck and downloads what was written', async ({ page }) => {
  const coming = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export', exact: true }).click();
  await expect(page.getByRole('menuitem')).toHaveCount(6);
  await page.getByRole('menuitem', { name: /^Export as PowerPoint in standard fonts/ }).click();
  const file = await coming;
  expect(file.suggestedFilename()).toBe('sample.pptx');
  const bytes = readFileSync(await file.path());
  expect(bytes.subarray(0, 2).toString()).toBe('PK');
  expect(bytes.equals(readFileSync(join(engine.root, 'build/sample.pptx')))).toBe(true);
  await expect(card(page)).toContainText('The PowerPoint file in standard fonts is ready.');
  await expect(card(page)).toContainText('build/sample.pptx');
  await card(page).getByRole('button', { name: 'Close' }).click();
  await expect(card(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Export', exact: true })).toBeFocused();

  // Left open, it makes room once the person goes on with the deck.
  await page.keyboard.press('Alt+Shift+2');
  await expect(card(page)).toContainText('build/sample.pptx');
  await page.mouse.move(2, 2);
  await page.locator('.dk-catch').focus();
  await page.keyboard.press('Tab');
  await page.keyboard.press('ArrowRight');
  await expect(card(page)).not.toContainText('build/sample.pptx');
  await card(page).getByRole('button', { name: '1 to look at' }).press('Enter');
  await expect(card(page)).toBeFocused();
  await expect(card(page)).toContainText('build/sample.pptx');
});

test('the person is told of elements in words, not by their ids', () => {
  const elements = [
    { id: 'e-body', type: 'text', text: 'Intake is **manual** and takes [[hours]] a month today' },
    { id: 'c-1', type: 'chart', exhibit: 'Hours freed' },
    { id: 'c-2', type: 'chart' },
    { id: 'l', type: 'connector' },
    { id: 'i-1', type: 'icon' },
    { id: 'body', type: 'text', text: 'Its id is a name of the pack’s' },
  ];
  const said = (message: string) =>
    inWords(message, elements, (text) => text.replace('[[hours]]', '900 hours'));
  expect(
    said('`e-gap` is a placeholder (“Q3 savings”); fill it, or waive it to export as it is.'),
  ).toBe('The placeholder “Q3 savings” still has to be filled in.');
  expect(said('Slide 3: `e-body` runs past its frame.')).toBe(
    'Slide 3: “Intake is manual and takes 900 hours a …” runs past its frame.',
  );
  expect(said('The exhibit title of `c-1` runs 1 line over.')).toBe(
    'The exhibit title of “Hours freed” runs 1 line over.',
  );
  expect(said('Slide 4: chart `c-2`: its arrows are shapes.')).toBe(
    'Slide 4: chart: its arrows are shapes.',
  );
  expect(said('`c-2` has a shadow.')).toBe('The chart has a shadow.');
  expect(said('Slide 2: connector `l` meets `c-1`, and stays when `c-1` is moved.')).toBe(
    'Slide 2: connector meets “Hours freed”, and stays when “Hours freed” is moved.',
  );
  // Names that are no element's stay: they are what to mend.
  expect(said('Icon `i-1` is not drawn: there is no icon `sheild`.')).toBe(
    'Icon is not drawn: there is no icon `sheild`.',
  );
  expect(said('`c-1` is not in the pack’s `body` font.')).toBe(
    '“Hours freed” is not in the pack’s `body` font.',
  );
});

test('keys export too, and the card leads to what is not ready', async ({ page }) => {
  await engine.tool('build_slide', {
    path: 'sample.deck',
    layout: 'title-only',
    elements: [
      { id: 't', zone: 'title', type: 'text', text: 'Savings to confirm' },
      { id: 'p', box: { x: 1, y: 3, w: 4, h: 1 }, type: 'placeholder', text: 'Q3 savings' },
    ],
  });
  const [file] = await Promise.all([
    page.waitForEvent('download'),
    page.keyboard.press('Alt+Shift+4'),
  ]);
  expect(file.suggestedFilename()).toBe('sample.html');
  await expect(card(page).getByRole('heading', { name: 'Before you share it' })).toBeVisible();
  await card(page)
    .getByRole('listitem')
    .filter({ hasText: 'Q3 savings' })
    .getByRole('button', { name: /^Go to slide/ })
    .click();
  await expect(page.locator('.dk-stage .dk-slide')).toContainText('Savings to confirm');

  await page.keyboard.press('Alt+Shift+6');
  await expect(card(page)).toContainText('The talk track is ready.');
  await expect(card(page).getByRole('listitem')).toHaveCount(1);
  await expect(card(page)).toContainText('(Savings to confirm).');
});

test('the card makes room for the details over the slide, and Escape puts it away', async ({
  page,
}) => {
  await page.setViewportSize({ width: 720, height: 900 });
  await page.locator('.dk-catch').focus();
  await page.keyboard.press('Alt+Shift+2');
  await expect(card(page)).toContainText('build/sample.pptx');
  await page.mouse.move(2, 2);
  await page.getByRole('button', { name: /^Details/ }).click();
  await expect(card(page).getByRole('button', { name: '1 to look at' })).toBeVisible();
  await expect(card(page)).not.toContainText('build/sample.pptx');
  const [left, right] = await Promise.all([
    card(page).boundingBox(),
    page.locator('#dk-details').boundingBox(),
  ]);
  expect(left!.x + left!.width).toBeLessThanOrEqual(right!.x);
  // One press closes one thing: the panel, what is picked, and then the card.
  await page.keyboard.press('Escape');
  await expect(page.locator('#dk-details')).not.toBeInViewport();
  await expect(card(page)).toBeVisible();
  await page.locator('.dk-stage g[data-id="e-title"]').first().click({ force: true });
  await page.keyboard.press('Escape');
  await expect(card(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(card(page)).toHaveCount(0);
});

test('an export that is stopped says why', async ({ page }) => {
  await engine.tool('set_notes', {
    path: 'sample.deck',
    slide: 1,
    notes: `See ${engine.root}/plan.md`,
  });
  await page.keyboard.press('Alt+Shift+1');
  await expect(card(page)).toContainText('The PowerPoint file was not exported.');
  await expect(card(page)).toContainText('Nothing was exported.');
  await expect(card(page)).toBeFocused();
  // Tried again from the card itself, closing it still leads back to the slide.
  await card(page).getByRole('button', { name: 'Close' }).focus();
  await page.keyboard.press('Alt+Shift+1');
  await expect(card(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(card(page)).toHaveCount(0);
  await expect(page.locator('body')).not.toBeFocused();

  // It does not take the keyboard from someone who is typing by then.
  let refuse = () => {};
  const asked = new Promise<void>((go) => (refuse = go));
  await page.route('**/api/deck/export', (route) => asked.then(() => route.continue()));
  await page.keyboard.press('Alt+Shift+1');
  await page.keyboard.press('Alt+Shift+n');
  await expect(page.locator('.dk-notes-field')).toBeFocused();
  refuse();
  await expect(card(page)).toContainText('The PowerPoint file was not exported.');
  await expect(page.locator('.dk-notes-field')).toBeFocused();
  expect(existsSync(join(engine.root, 'build/sample.pptx'))).toBe(false);
});

test('an export has the last edit in it, and can be stopped', async ({ page }) => {
  await page.locator('.dk-thumb').nth(1).click();
  await page.keyboard.press('Alt+Shift+n');
  // The field takes the keys a moment after it opens.
  await expect(page.locator('.dk-notes-field')).toBeFocused();
  await page.locator('.dk-notes-field').fill('Pause here, then say the number.');
  await page.locator('.dk-thumb').nth(1).focus();
  const [file] = await Promise.all([
    page.waitForEvent('download'),
    page.keyboard.press('Alt+Shift+6'),
  ]);
  expect(readFileSync(await file.path(), 'utf8')).toContain('> Pause here, then say the number.');
  // The file is the one the card is about, whatever is in the folder by now.
  writeFileSync(join(engine.root, 'build/sample.script.md'), 'Another');
  const [again] = await Promise.all([
    page.waitForEvent('download'),
    card(page).getByRole('button', { name: 'Download again' }).click(),
  ]);
  expect(readFileSync(await again.path(), 'utf8')).toContain('Pause here');

  // One that never ends does not stand in the way of the next.
  await page.route('**/api/deck/export', () => {}, { times: 1 });
  await page.keyboard.press('Alt+Shift+3');
  await card(page).getByRole('button', { name: 'Stop the export' }).click();
  await expect(card(page)).toHaveCount(0);
  await Promise.all([page.waitForEvent('download'), page.keyboard.press('Alt+Shift+3')]);
  await expect(card(page)).toContainText('The PDF is ready.');
});

test('an export waits for edits that are slow to arrive, what was deleted too', async ({
  page,
}) => {
  const script = async () => {
    const [file] = await Promise.all([
      page.waitForEvent('download'),
      page.keyboard.press('Alt+Shift+6'),
    ]);
    return readFileSync(await file.path(), 'utf8');
  };
  // A slow connection: the engine calls its own copy saved while the edit is on its way.
  let slow = false;
  await page.routeWebSocket(/\/ws/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((m) => void setTimeout(() => server.send(m), slow ? 2000 : 0));
  });
  await page.reload();
  const thumbs = page.locator('.dk-thumb');
  await expect(thumbs).toHaveCount(7);
  await expect(page.locator('.dc-connection')).toHaveText('Saved');
  const title = 'We ask the group to fund the Q2 pilot';
  await thumbs.nth(6).click();
  expect(await script()).toContain(title);
  slow = true;
  await page.keyboard.press('Alt+Backspace');
  await expect(thumbs).toHaveCount(6);
  // Longer than the page waits before it asks whether the deck is saved.
  await page.waitForTimeout(1000);
  expect(await script()).not.toContain(title);
});

test('a card that comes while the details are open is seen before it makes room', async ({
  page,
}) => {
  await page.setViewportSize({ width: 720, height: 900 });
  await page.getByRole('button', { name: /^Details/ }).click();
  await page.locator('.dk-catch').focus();
  await page.keyboard.press('Alt+Shift+2');
  await expect(card(page)).toContainText('build/sample.pptx');
  await page.mouse.move(2, 2);
  await expect(card(page)).toContainText('build/sample.pptx');
});

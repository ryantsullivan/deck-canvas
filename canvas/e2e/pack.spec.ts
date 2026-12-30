import { expect, test, type Page } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Engine } from './engine';

const packs = join(dirname(fileURLToPath(import.meta.url)), '../../examples/packs');

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start(undefined, undefined, { DECK_CANVAS_PACKS: packs });
});
test.afterEach(() => engine.stop());

async function open(page: Page, pack: string) {
  const file = join(engine.root, 'sample.deck/deck.json');
  const deck = JSON.parse(readFileSync(file, 'utf8')) as { pack: { name: string } };
  deck.pack = { name: pack };
  writeFileSync(file, JSON.stringify(deck));
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

const drawn = (page: Page) => page.locator('.dk-stage .dk-slide svg').innerHTML();

/** How many faces of Inter the page has loaded. */
const inter = (page: Page) =>
  page.evaluate(
    () => [...document.fonts].filter((f) => f.family === 'Inter' && f.status === 'loaded').length,
  );

test('a deck is drawn in its own pack, with the fonts the pack ships', async ({ page }) => {
  await open(page, 'larkspur');
  expect(await drawn(page)).toContain('#5b3a86');
  await expect(page.getByText('is not installed')).toHaveCount(0);
  // It ships no fonts, and is drawn in the neutral pack's.
  expect(await inter(page)).toBe(3);
});

test('the presenter view draws the deck in its own pack too', async ({ page }) => {
  await open(page, 'larkspur');
  const popup = page.waitForEvent('popup');
  await page.keyboard.press('Alt+Shift+S');
  const view = await popup;
  const now = view.locator('.dk-presenter-now .dk-slide svg');
  await expect(now).toBeVisible();
  expect(await now.innerHTML()).toContain('#5b3a86');
  expect(await inter(view)).toBe(3);
});

test('a pack that could not be read is said, and read again', async ({ page }) => {
  let down = true;
  await page.route('**/api/deck/pack?*', (route) => (down ? route.abort() : route.continue()));
  await open(page, 'larkspur');
  const said = page.getByText('The brand pack could not be read');
  await expect(said).toBeVisible();
  expect(await drawn(page)).not.toContain('#5b3a86');
  down = false;
  await expect(said).toHaveCount(0);
  await expect.poll(() => drawn(page)).toContain('#5b3a86');
});

test('the neutral pack brings its fonts to the page', async ({ page }) => {
  await open(page, 'neutral');
  expect(await inter(page)).toBe(3);
});

test('the page breaks lines where the real widths of the font fill the frame', async ({ page }) => {
  await open(page, 'neutral');
  const width = 4;
  const { slide } = await engine.tool<{ slide: string }>('build_slide', {
    path: 'sample.deck',
    layout: 'blank',
    mode: 'direct',
    elements: [
      {
        id: 'words',
        type: 'text',
        box: { x: 1, y: 1, w: width, h: 4 },
        text: 'Will Wye Mutual fill in all its illegible intake forms while claims wait millions of minutes, willy-nilly, in an unlit mailroom?',
      },
    ],
  });
  await page.locator(`[data-slide="${slide}"]`).first().click();
  const words = page.locator('.dk-stage .dk-slide svg text').filter({ hasText: /./ });
  await expect(words.filter({ hasText: 'Will Wye' })).toHaveCount(1);
  const lines = await words.evaluateAll((all) => {
    const texts = all as unknown as SVGTextElement[];
    const wide = (t: SVGTextElement, text: string) => {
      const copy = t.cloneNode(true) as SVGTextElement;
      copy.textContent = text;
      t.after(copy);
      const w = copy.getComputedTextLength();
      copy.remove();
      return w / 96;
    };
    return texts.map((t, i) => {
      const next = texts[i + 1]?.textContent?.split(' ')[0];
      const own = t.textContent ?? '';
      return { own: wide(t, own), more: next ? wide(t, `${own} ${next}`) : Infinity };
    });
  });
  expect(lines.length).toBeGreaterThan(2);
  for (const l of lines) {
    expect(l.own).toBeLessThanOrEqual(width + 0.01);
    expect(l.more).toBeGreaterThan(width - 0.01);
  }
});

test('a deck whose pack is not installed says so and still opens', async ({ page }) => {
  await open(page, 'gone');
  await expect(page.getByText('`gone` is not installed')).toBeVisible();
});

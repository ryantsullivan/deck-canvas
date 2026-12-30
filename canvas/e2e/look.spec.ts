import { expect, test, type Page } from '@playwright/test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Element } from '../src/deck';
import { isHint } from '../src/slides';
import { Engine } from './engine';

const packs = join(dirname(fileURLToPath(import.meta.url)), '../../examples/packs');

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start(undefined, undefined, { DECK_CANVAS_PACKS: packs });
});
test.afterEach(() => engine.stop());

interface Read {
  layout: string;
  elements: { id: string; zone?: string; type: string; text?: string }[];
}
const ids = async () => {
  const out = await engine.tool<{ slides: { id: string }[] }>('read_deck', { path: 'sample.deck' });
  return out.slides.map((s) => s.id);
};
const slide = async (id: string) =>
  (await engine.tool<{ slide: Read }>('read_slide', { path: 'sample.deck', slide: id })).slide;
const deck = () =>
  JSON.parse(readFileSync(join(engine.root, 'sample.deck/deck.json'), 'utf8')) as {
    pack?: { name: string; version?: string };
  };

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

test('the person adds a slide with a layout, and changes the layout of one', async ({ page }) => {
  await open(page);
  const before = await ids();
  await page.keyboard.press('Alt+Shift+L');
  const dialog = page.getByRole('dialog', { name: 'New slide with a layout' });
  await expect(dialog.getByRole('option')).toHaveCount(30);
  await expect(dialog.locator('.dk-slide svg')).toHaveCount(30);
  await page.keyboard.type('two by two');
  await expect(dialog.getByRole('option').first()).toHaveAccessibleName(/^Two by two /);
  await page.keyboard.press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect.poll(async () => (await ids()).length).toBe(before.length + 1);
  const added = (await ids()).find((id) => !before.includes(id))!;
  const made = await slide(added);
  expect(made.layout).toBe('two-by-two');
  expect(made.elements.length).toBeGreaterThan(4);
  // The page knows them for empty boxes by what the deck model has them say.
  expect(made.elements.every((e) => isHint(e as Element))).toBe(true);

  // The rail names the layout and changes it. Nobody wrote in the placeholders, so new ones come.
  const look = page.getByRole('region', { name: 'Look' });
  await look.getByRole('button', { name: /^Change layout: Two by two/i }).click();
  await page.getByRole('combobox', { name: 'Layout' }).fill('statement');
  await page.getByRole('option', { name: /^Statement/ }).click();
  await expect.poll(async () => (await slide(added)).layout).toBe('statement');
  await expect(look.getByRole('button', { name: 'Change layout: Statement' })).toBeFocused();

  // One step of undo puts the slide back as it was.
  await page.keyboard.press('Control+z');
  await expect.poll(async () => await slide(added)).toEqual(made);
});

test('the page knows the empty boxes of every layout as the deck model has them say', async ({
  page,
}) => {
  await open(page);
  for (const layout of ['scorecard', 'recommendation', 'process', 'roadmap', 'picture-left']) {
    const before = await ids();
    await page.keyboard.press('Alt+Shift+L');
    await page.getByRole('combobox', { name: 'Layout' }).fill(layout.replace('-', ' '));
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await ids()).length).toBe(before.length + 1);
    const made = await slide((await ids()).find((id) => !before.includes(id))!);
    expect(made.layout).toBe(layout);
    expect(made.elements.filter((e) => !isHint(e as Element))).toEqual([]);
  }
});

test('what a slide says is kept in its new layout', async ({ page }) => {
  await open(page);
  const [, second] = await ids();
  await page.locator(`[data-slide="${second}"]`).first().click();
  const texts = (s: Read) => s.elements.flatMap((e) => (e.type === 'text' ? [e.text] : [])).sort();
  const before = await slide(second!);
  await page.keyboard.press('Alt+Shift+E');
  await page.getByRole('combobox', { name: 'Layout' }).fill('two by two');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await slide(second!)).layout).toBe('two-by-two');
  expect(texts(await slide(second!))).toEqual(texts(before));
});

test('the person draws the deck with another brand pack', async ({ page }) => {
  await open(page);
  const look = page.getByRole('region', { name: 'Look' });
  await look.getByRole('button', { name: 'Change brand: Neutral' }).click();
  const options = page.getByRole('option');
  await expect(options).toHaveCount(2);
  await expect(page.getByRole('option', { name: /^Neutral.*In use/ })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await page.keyboard.type('lark');
  await page.keyboard.press('Enter');
  await expect(look.getByRole('button', { name: 'Change brand: Larkspur' })).toBeVisible();
  await expect.poll(() => page.locator('.dk-stage .dk-slide svg').innerHTML()).toContain('#5b3a86');
  await expect.poll(() => deck().pack?.name).toBe('larkspur');
  expect(deck().pack?.version).toMatch(/^\d/);
  await page.keyboard.press('Control+z');
  await expect(look.getByRole('button', { name: 'Change brand: Neutral' })).toBeVisible();
});

test('choosing the brand pack in use changes nothing', async ({ page }) => {
  await open(page);
  const before = deck();
  const look = page.getByRole('region', { name: 'Look' });
  await look.getByRole('button', { name: 'Change brand: Neutral' }).click();
  await page.getByRole('option', { name: /^Neutral.*In use/ }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(look.getByRole('button', { name: 'Change brand: Neutral' })).toBeVisible();
  expect(deck()).toEqual(before);
});

test('the layout picker closes when its slide leaves the deck', async ({ page, context }) => {
  await open(page);
  const other = await context.newPage();
  await open(other);
  const [, second] = await ids();
  await page.locator(`[data-slide="${second}"]`).first().click();
  await page.keyboard.press('Alt+Shift+E');
  await expect(page.getByRole('combobox', { name: 'Layout' })).toBeVisible();
  await other.locator(`[data-slide="${second}"]`).first().click();
  await other.keyboard.press('Alt+Backspace');
  await expect(page.getByRole('combobox', { name: 'Layout' })).toHaveCount(0);
  await expect(
    page.getByText('The slide was removed while its layout was being changed.'),
  ).toBeVisible();
});

test('a pack without the layouts of some slides says which', async ({ page }) => {
  const folder = mkdtempSync(join(tmpdir(), 'deck-pack-'));
  const zone = { name: 'main', role: 'body', rect: [0.6, 1.5, 12, 5] };
  const title = { name: 'title', role: 'title', rect: [0.6, 0.5, 12, 0.8] };
  writeFileSync(
    join(folder, 'pack.json'),
    JSON.stringify({
      deckPack: 1,
      name: 'moss',
      label: 'Moss',
      version: '1.0.0',
      layouts: [{ name: 'exhibit', label: 'Exhibit', use: 'One exhibit.', zones: [title, zone] }],
    }),
  );
  await engine.stop();
  engine = await Engine.start(undefined, undefined, { DECK_CANVAS_PACKS: folder });
  await open(page);
  const look = page.getByRole('region', { name: 'Look' });
  await look.getByRole('button', { name: 'Change brand: Neutral' }).click();
  await page.getByRole('option', { name: /^Moss/ }).click();
  const lost = look.getByText(
    /^This brand pack has no place for some of the content of slides 3, 4/,
  );
  await expect(lost).toBeVisible();
  await page.keyboard.press('Control+z');
  await expect(lost).toHaveCount(0);
  rmSync(folder, { recursive: true });
});

test('an open page takes on a change to the files of its pack', async ({ page }) => {
  const folder = join(engine.root, 'packs/moss');
  mkdirSync(folder, { recursive: true });
  const write = (label: string, accent: string) => {
    writeFileSync(join(folder, 'tokens.json'), JSON.stringify({ color: { accent } }));
    writeFileSync(
      join(folder, 'pack.json'),
      JSON.stringify({ deckPack: 1, name: 'moss', label, version: '1.0.0' }),
    );
  };
  write('Moss', '#2f6b4f');
  await engine.tool('set_pack', { path: 'sample.deck', pack: 'moss' });
  await open(page);
  const look = page.getByRole('region', { name: 'Look' });
  await expect(look.getByRole('button', { name: 'Change brand: Moss', exact: true })).toBeVisible();
  write('Moss and stone', '#7a4f2a');
  await expect(look.getByRole('button', { name: 'Change brand: Moss and stone' })).toBeVisible({
    timeout: 10_000,
  });
});

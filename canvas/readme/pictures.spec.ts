// The README's pictures, taken from a real engine on `examples/readme.deck`. Each test is one picture,
// written to `assets/readme/<name>.png`, or to the folder README_PICTURES names.
import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { Engine } from '../e2e/engine';

const out =
  process.env.README_PICTURES ??
  join(dirname(fileURLToPath(import.meta.url)), '../../assets/readme');
const path = 'claims.deck';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start('examples/readme.deck', path);
});
test.afterEach(() => engine.stop());

async function open(page: Page, slide: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await page
    .locator('.dk-thumb')
    .nth(slide - 1)
    .click();
  await expect(page.locator('.dk-thumb').nth(slide - 1)).toHaveAttribute('aria-current', 'true');
}

async function take(page: Page, name: string) {
  await page.evaluate(() => document.fonts.ready);
  // Away from the slides, so nothing shows as pointed at.
  await page.mouse.move(700, 5);
  // Menus, cards and slides that fade in have come to rest.
  await page.waitForTimeout(600);
  mkdirSync(out, { recursive: true });
  await page.screenshot({ path: join(out, `${name}.png`) });
}

/** Click the middle of an element on the slide that is open. */
async function select(page: Page, id: string) {
  const box = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

const rail = (page: Page) => page.getByRole('complementary', { name: 'Comments and suggestions' });

test('canvas', async ({ page }) => {
  await open(page, 3);
  await take(page, 'canvas');
});

test('all-files', async ({ page }) => {
  const first = join(engine.root, path);
  const { slides, ...deck } = JSON.parse(readFileSync(join(first, 'deck.json'), 'utf8'));
  const others = ['Hours by team, March', 'Pilot readout', 'Intake checklist', 'Budget for 2027'];
  for (const [i, title] of others.entries()) {
    const to = join(engine.root, 'team', `${title.toLowerCase().replace(/\W+/g, '-')}.deck`);
    cpSync(first, to, { recursive: true });
    // Each begins with another slide, which is its picture.
    const from = 2 + i;
    const own = { ...deck, title, slides: [...slides.slice(from), ...slides.slice(0, from)] };
    writeFileSync(join(to, 'deck.json'), JSON.stringify(own));
  }
  await open(page, 1);
  await page.getByRole('link', { name: 'All files' }).click();
  const pictures = page.getByRole('main').locator('img');
  await expect(pictures).toHaveCount(5);
  for (const picture of await pictures.all())
    await expect.poll(() => picture.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(640);
  await take(page, 'all-files');
});

test('storyline', async ({ page }) => {
  await open(page, 1);
  await page.keyboard.press('Alt+S');
  await expect(page.getByRole('textbox', { name: 'Title of slide 1' })).toBeVisible();
  await take(page, 'storyline');
});

test('suggestion', async ({ page }) => {
  await engine.tool('edit_slide', {
    path,
    slide: 's-hours',
    mode: 'suggest',
    reason: 'Say what the hours are for, which is what the group asked last time',
    set: [
      {
        id: 'e-title',
        zone: 'title',
        type: 'text',
        text: 'Automating intake frees **1,900 hours** a quarter for complex claims',
      },
    ],
  });
  await open(page, 3);
  await expect(rail(page).locator('[data-change]')).toBeVisible();
  await take(page, 'suggestion');
});

test('dense-page', async ({ page }) => {
  const status = 'e2e/pages.deck/slides/s-status.html';
  cpSync(status, join(engine.root, path, 'slides', 's-status.html'));
  const file = join(engine.root, path, 'deck.json');
  const deck = JSON.parse(readFileSync(file, 'utf8')) as { slides: string[] };
  deck.slides.splice(2, 0, 's-status');
  writeFileSync(file, JSON.stringify(deck));
  await open(page, 3);
  await take(page, 'dense-page');
});

test('ask-claude', async ({ page }) => {
  await open(page, 5);
  await select(page, 'e-flow');
  await rail(page).getByRole('button', { name: 'Ask AI' }).click();
  await rail(page)
    .getByRole('textbox', { name: 'Question for the AI' })
    .fill('Can you show who handles the claims that come back?');
  await take(page, 'ask-claude');
});

test('chart-data', async ({ page }) => {
  await open(page, 3);
  await page.locator('.dk-stage g[data-id="e-chart"]').first().dblclick({ force: true });
  await expect(page.getByRole('region', { name: 'Data', exact: true })).toBeVisible();
  await take(page, 'chart-data');
});

test('presenter', async ({ page }) => {
  await open(page, 3);
  const popup = page.waitForEvent('popup');
  await page.keyboard.press('Alt+Shift+S');
  const view = await popup;
  await view.setViewportSize({ width: 1440, height: 900 });
  await expect(view.getByRole('main', { name: 'Presenter view' })).toBeVisible();
  await expect(view.locator('.dk-presenter-now .dk-slide svg')).toBeVisible();
  await take(view, 'presenter');
});

test('export', async ({ page }) => {
  await open(page, 4);
  await page.getByRole('button', { name: 'Export', exact: true }).click();
  await expect(page.getByRole('menuitem').first()).toBeVisible();
  await take(page, 'export');
});

test('dark', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await open(page, 6);
  await take(page, 'dark');
});

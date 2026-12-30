import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
const path = 'new.deck';
test.beforeEach(async ({ page }) => {
  engine = await Engine.start();
  await engine.tool('new_deck', { path, title: 'Quarterly review' });
  await page.goto((await engine.tool<{ link: string }>('open_deck', { path })).link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
});
test.afterEach(() => engine.stop());

test('a new deck says how to go on, until it has a second slide', async ({ page }) => {
  const begin = page.getByRole('region', { name: 'Where to begin' });
  await begin.getByRole('button', { name: 'Ask AI' }).click();
  await expect(page.getByRole('textbox', { name: 'Question for the AI' })).toBeFocused();
  await begin.getByRole('button', { name: 'New slide with a layout' }).click();
  await page.getByRole('dialog').getByRole('option').first().click();
  await expect(page.locator('.dk-thumb')).toHaveCount(2);
  await expect(begin).toHaveCount(0);
  // Nor does it come back with only the first slide left.
  await page.keyboard.press('Alt+Backspace');
  await expect(page.locator('.dk-thumb')).toHaveCount(1);
  await expect(page.locator('.dk-thumb')).toHaveAttribute('aria-current', 'true');
  await expect(begin).toHaveCount(0);
});

test('the way to begin stays closed once it is closed', async ({ page }) => {
  const begin = page.getByRole('region', { name: 'Where to begin' });
  await begin.getByRole('button', { name: 'Close' }).click();
  await expect(begin).toHaveCount(0);
  await page.reload();
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await expect(begin).toHaveCount(0);
});

test('a deck without slides offers one', async ({ page }) => {
  await page.locator('.dk-stage').focus();
  await page.keyboard.press('Alt+Backspace');
  await expect(page.getByRole('heading', { name: 'This deck has no slides' })).toBeVisible();
  await page.getByRole('main').getByRole('button', { name: 'New slide', exact: true }).click();
  await expect(page.locator('.dk-thumb')).toHaveCount(1);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
});

test('the deck is renamed where its title stands', async ({ page }) => {
  const name = page.getByRole('textbox', { name: 'Deck title' });
  const inFile = async () => (await engine.tool<{ title: string }>('read_deck', { path })).title;
  await name.fill('Half-year review');
  await name.press('Enter');
  await expect(page).toHaveTitle('Half-year review');
  await expect.poll(inFile).toBe('Half-year review');
  // Escape and an empty title leave it as it was.
  await name.fill('Something else');
  await name.press('Escape');
  await expect(name).toHaveValue('Half-year review');
  await name.fill(' ');
  await name.blur();
  await expect(name).toHaveValue('Half-year review');
  await page.locator('.dk-stage').focus();
  await page.keyboard.press('Control+z');
  await expect(name).toHaveValue('Quarterly review');
});

test('a title typed while the engine is away is saved when it is back', async ({ page }) => {
  const name = page.getByRole('textbox', { name: 'Deck title' });
  await name.fill('Half-year review');
  engine.crash();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await name.press('Enter');
  await expect(name).toHaveValue('Half-year review');
  engine = await Engine.in(engine.root);
  const inFile = async () => (await engine.tool<{ title: string }>('read_deck', { path })).title;
  await expect.poll(inFile, { timeout: 15_000 }).toBe('Half-year review');
});

test('every key is on one sheet, which one Escape closes', async ({ page }) => {
  await page.locator('.dk-stage').focus();
  await page.keyboard.press('Control+/');
  const sheet = page.getByRole('dialog', { name: 'Keyboard shortcuts' });
  await expect(sheet.getByText('New slide', { exact: true })).toBeAttached();
  await expect(sheet).toHaveCSS('opacity', '1');
  expect(await sheet.evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await expect(page.locator('.dk-stage')).toBeFocused();
});

type Drawn = { type: string; zone?: string; text?: string; box?: { w: number; h: number } };
const elements = async (n: number) =>
  (await engine.tool<{ slide: { elements: Drawn[] } }>('read_slide', { path, slide: n })).slide
    .elements;

test('typing right after New slide is its title, and an empty box takes words at once', async ({
  page,
}) => {
  await page.getByRole('button', { name: 'New slide', exact: true }).click();
  await expect(page.locator('.dk-stage g[data-id="e-main"]')).toBeVisible();
  await page.keyboard.type('We need 4,000 to run the fair');
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-thumb')).toHaveCount(2);

  // Enter goes on to the box that waits. Left alone it is as it was, and one press takes words too,
  // without what the box said.
  await expect(page.locator('.dk-retype')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  const body = page.locator('.dk-stage g[data-id="e-main"]').first();
  await body.click({ force: true });
  await expect(page.getByRole('heading', { name: 'Empty box' })).toBeVisible();
  await page.keyboard.type('- Stalls cost most');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Prizes');
  await expect(page.getByRole('heading', { name: 'Text', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect
    .poll(() => elements(2))
    .toMatchObject([
      { type: 'text', zone: 'title', text: 'We need 4,000 to run the fair' },
      { type: 'text', zone: 'main', text: '- Stalls cost most\n- Prizes' },
    ]);

  // Typing on words goes on after them, and a place of the layout left without any waits again.
  await page.keyboard.type('!');
  await page.keyboard.press('Escape');
  await expect.poll(async () => (await elements(2))[1]!.text).toBe('- Stalls cost most\n- Prizes!');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Delete');
  await page.keyboard.press('Escape');
  await expect
    .poll(async () => (await elements(2))[1])
    .toMatchObject({ type: 'placeholder', text: 'Text, chart, table or picture' });
});

test('a chart fills the empty box, or finds room beside the words', async ({ page }) => {
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('Costs');
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-retype')).toBeVisible();
  // From within the box too.
  await page.keyboard.press('Alt+c');
  await expect
    .poll(() => elements(2))
    .toMatchObject([{ type: 'text' }, { type: 'chart', zone: 'main' }]);
  await page.keyboard.press('Escape');

  await page.keyboard.press('Alt+n');
  await page.locator('.dk-stage g[data-id="e-main"]').first().dblclick({ force: true });
  for (let i = 0; i < 9; i++) {
    await page.keyboard.type('Stalls');
    if (i < 8) await page.keyboard.press('Enter');
  }
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Alt+c');
  const chart = page.locator('.dk-selection');
  await expect(chart).toHaveCount(1);
  const at = (await chart.boundingBox())!;
  for (const line of await page.locator('.dk-stage g[data-id="e-main"] text').all()) {
    const words = (await line.boundingBox())!;
    const apart =
      words.x + words.width < at.x || words.y + words.height < at.y || at.y + at.height < words.y;
    expect(apart).toBe(true);
  }
});

test('an icon on a slide with a chart is in sight', async ({ page }) => {
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('Costs');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Alt+c');
  const columns = page.locator('.dk-editor .dk-slide g[data-id] rect[fill]');
  await expect(columns.first()).toBeAttached();
  await page.keyboard.press('Escape');
  // Moved by hand, it has a box of its own.
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('ArrowRight');
  await expect.poll(async () => 'box' in (await elements(2))[1]!).toBe(true);
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await page.keyboard.press('Alt+i');
  await page.keyboard.type('phone');
  await page.keyboard.press('Enter');
  const icon = page.locator('.dk-selection');
  await expect(icon).toHaveCount(1);
  const at = (await icon.boundingBox())!;
  for (const column of await columns.all()) {
    const c = (await column.boundingBox())!;
    const apart =
      at.x + at.width <= c.x ||
      c.x + c.width <= at.x ||
      at.y + at.height <= c.y ||
      c.y + c.height <= at.y;
    expect(apart).toBe(true);
  }
});

test('a press beside the slide lets go, and an emptied slide gets its boxes back', async ({
  page,
}) => {
  await page.locator('.dk-stage g[data-id="e-title"]').first().click({ force: true });
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.locator('.dk-stage').click({ button: 'right', position: { x: 200, y: 8 } });
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await expect(page.getByRole('menu', { name: 'This slide' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);

  await page.locator('.dk-stage').focus();
  await page.keyboard.press('Control+a');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Delete');
  const empty = page.getByRole('region', { name: 'Nothing on this slide' });
  await empty.getByRole('button', { name: 'Bring back empty boxes' }).click();
  await expect(empty).toHaveCount(0);
  await expect
    .poll(() => elements(1))
    .toMatchObject([
      { type: 'placeholder', text: 'Title' },
      { type: 'placeholder', text: 'Subtitle' },
    ]);
  // Boxes nobody wrote in are not part of the talk.
  await expect(page.locator('.dk-stage g[data-id="e-lede"]')).toBeVisible();
  await page.keyboard.press('Control+Enter');
  const talk = page.locator('.dk-show');
  await expect(talk.locator('svg').first()).toBeVisible();
  await expect(talk.getByText('Subtitle')).toHaveCount(0);
});

test('a new deck is typed in at once, and an empty box takes a table as well as words', async ({
  page,
}) => {
  // As the page for all decks makes one.
  const made = await page.evaluate(async (title) => {
    const body = JSON.stringify({ title });
    const headers = { 'content-type': 'application/json' };
    const answer = await fetch('/api/deck/new', { method: 'POST', headers, body });
    return ((await answer.json()) as { path: string }).path;
  }, 'Claims review');
  await page.goto((await engine.tool<{ link: string }>('open_deck', { path: made })).link);
  const last = async () => {
    const read = await engine.tool<{ slide: { elements: Record<string, unknown>[] } }>(
      'read_slide',
      { path: made, slide: await page.locator('.dk-thumb').count() },
    );
    return read.slide.elements;
  };
  await expect(page.locator('.dk-catch')).toBeFocused();
  await page.keyboard.type('Half-year results');
  await page.keyboard.press('Control+Enter');
  await expect.poll(async () => (await last())[1]!.text).toBe('Half-year results');

  // Typed words are points where the layout has points, with no sign to type first.
  await page.keyboard.press('Alt+n');
  const body = page.locator('.dk-stage g[data-id="e-main"]').first();
  await body.dblclick({ force: true });
  await page.keyboard.type('Fewer hand-offs');
  await page.keyboard.press('Enter');
  await page.keyboard.type('One owner');
  await page.keyboard.press('Control+Enter');
  await expect
    .poll(async () => (await last()).find((e) => e.id === 'e-main')?.text)
    .toBe('- Fewer hand-offs\n- One owner');

  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-thumb')).toHaveCount(3);
  await body.click({ force: true });
  const fill = page.getByRole('group', { name: 'Put in this box' });
  await fill.getByRole('button', { name: 'Table' }).click();
  // It is typed in at once, and has the place of the box.
  await expect(page.locator('.dk-typing')).toBeFocused();
  await expect(fill).toHaveCount(0);
  await expect
    .poll(async () => (await last()).map((e) => e.type))
    .toEqual(['placeholder', 'table']);
});

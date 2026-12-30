import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

// What a person's hands do without thinking: fingers on the slide, keys while typing, the end of a
// line dropped where it is wanted, and the arrows of the suggestions bar.

test.use({ hasTouch: true });

let engine: Engine;
test.beforeEach(async ({ page }) => {
  engine = await Engine.start();
  await page.setViewportSize({ width: 1440, height: 900 });
});
test.afterEach(() => engine.stop());

const deck = { path: 'sample.deck' };
interface Element {
  id: string;
  type: string;
  zone?: string;
  text?: string;
  box?: { x: number; y: number; w: number; h: number };
  from?: { element?: string; x?: number; y?: number };
  to?: { element?: string; x?: number; y?: number };
}
const elements = async (slide: number) =>
  (await engine.tool<{ slide: { elements: Element[] } }>('read_slide', { ...deck, slide })).slide
    .elements;

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', deck);
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-catch')).toHaveAttribute(
    'aria-label',
    new RegExp(`Slide ${n} of`),
  );
  await expect(page.locator('.dk-editor svg').first()).toBeVisible();
}

test('two fingers zoom the slide and move the view, and never what is under them', async ({
  page,
}) => {
  await open(page, 4);
  const touch = await page.context().newCDPSession(page);
  const fingers = (type: string, ...at: [number, number][]) =>
    touch.send('Input.dispatchTouchEvent', {
      type: type as 'touchStart',
      touchPoints: at.map(([x, y], id) => ({ x, y, id })),
    });
  const slide = page.locator('.dk-editor');
  const place = async () => (await slide.boundingBox())!;
  const before = await elements(4);
  const chart = (await page.locator('.dk-stage g[data-id="e-effort"]').first().boundingBox())!;
  const [x, y] = [chart.x + chart.width / 2, chart.y + chart.height / 2];
  const { width } = await place();

  await fingers('touchStart', [x - 40, y]);
  await fingers('touchMove', [x - 44, y]);
  await fingers('touchStart', [x - 44, y], [x + 40, y]);
  for (let i = 1; i <= 8; i++) await fingers('touchMove', [x - 44 - i * 8, y], [x + 40 + i * 8, y]);
  await fingers('touchEnd');
  await expect.poll(async () => (await place()).width).toBeGreaterThan(width * 1.5);
  await expect(page.locator('.dk-selection')).toHaveCount(1);

  // Side by side they move the view.
  const zoomed = await place();
  await fingers('touchStart', [x - 40, y]);
  await fingers('touchStart', [x - 40, y], [x + 40, y]);
  for (let i = 1; i <= 5; i++)
    await fingers('touchMove', [x - 40, y - i * 20], [x + 40, y - i * 20]);
  await fingers('touchEnd');
  await expect.poll(async () => zoomed.y - (await place()).y).toBeGreaterThan(60);
  expect((await place()).width).toBeCloseTo(zoomed.width, 0);

  expect(await elements(4)).toEqual(before);
  await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();

  // A quick swipe to the side, in few and large steps, does not zoom.
  await fingers('touchStart', [x - 100, y]);
  await fingers('touchStart', [x - 100, y], [x - 20, y]);
  for (let i = 1; i <= 4; i++)
    await fingers('touchMove', [x - 100 + i * 40, y], [x - 20 + i * 40, y]);
  await fingers('touchEnd');
  await page.waitForTimeout(100);
  expect((await place()).width).toBeCloseTo(zoomed.width, 0);

  // One finger still moves a thing.
  await page.keyboard.press('Control+0');
  await expect.poll(async () => (await place()).width).toBeCloseTo(width, 0);
  await fingers('touchStart', [x, y]);
  for (let i = 1; i <= 5; i++) await fingers('touchMove', [x, y + i * 10]);
  await fingers('touchEnd');
  await expect
    .poll(async () => (await elements(4)).find((e) => e.id === 'e-effort')?.box)
    .toBeTruthy();
});

test('a finger that rests on a thing opens its menu, and drags nothing after', async ({ page }) => {
  await open(page, 4);
  const touch = await page.context().newCDPSession(page);
  const finger = (type: string, ...at: [number, number][]) =>
    touch.send('Input.dispatchTouchEvent', {
      type: type as 'touchStart',
      touchPoints: at.map(([x, y]) => ({ x, y, id: 0 })),
    });
  const before = await elements(4);
  const chart = (await page.locator('.dk-stage g[data-id="e-effort"]').first().boundingBox())!;
  const [x, y] = [chart.x + chart.width / 2, chart.y + chart.height / 2];
  const menu = page.getByRole('menu');
  await finger('touchStart', [x, y]);
  await finger('touchMove', [x + 3, y + 2]);
  await expect(menu).toBeVisible();
  for (let i = 1; i <= 5; i++) await finger('touchMove', [x + 3, y + i * 20]);
  await finger('touchEnd');
  await expect(menu.getByRole('menuitem', { name: /Copy/ }).first()).toBeVisible();
  expect(await elements(4)).toEqual(before);
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();

  // Two fingers that rest open nothing.
  const two = (type: string, ids: number[]) =>
    touch.send('Input.dispatchTouchEvent', {
      type: type as 'touchStart',
      touchPoints: ids.map((id) => ({ x: x + id * 60, y, id })),
    });
  await two('touchStart', [0]);
  await two('touchStart', [0, 1]);
  await page.waitForTimeout(900);
  await two('touchEnd', []);
  await expect(menu).toHaveCount(0);
});

test('in a small window the bar keeps off the Details button', async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 450 });
  await open(page, 4);
  const details = page.locator('.dc-panel-toggle');
  await expect(details).toBeVisible();
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  for (const id of ['e-title', 'e-effort']) {
    const thing = page.locator(`.dk-stage g[data-id="${id}"]`).first();
    await thing.click({ force: true });
    await expect(bar).toBeVisible();
    const [a, b] = [(await bar.boundingBox())!, (await details.boundingBox())!];
    const over =
      a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
    expect(over, id).toBe(false);
    await page.keyboard.press('Escape');
  }
});

test('comment, ask and new slide work while words are typed, and Enter leaves a title', async ({
  page,
}) => {
  await open(page, 7);
  const title = page.locator('.dk-stage g[data-id="e-title"]').first();
  await title.dblclick({ force: true });
  const field = page.locator('.dk-retype');
  await expect(field).toBeVisible();
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Fund the pilot');
  await page.keyboard.press('Alt+m');
  await expect(page.getByRole('textbox', { name: 'Comment' })).toBeFocused();
  await expect(field).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect
    .poll(async () => (await elements(7)).find((e) => e.id === 'e-title')?.text)
    .toBe('Fund the pilot');

  // With no box left to fill, what is typed after Enter is not stuck to the title.
  await title.dblclick({ force: true });
  await expect(field).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await expect(page.locator('.dk-catch')).toBeFocused();

  await page.keyboard.press('Alt+n');
  await page.keyboard.type('What we saw');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Calls were answered sooner');
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('What we ask');
  await page.keyboard.press('Escape');
  await expect
    .poll(async () => (await elements(8)).map((e) => e.text))
    .toEqual(['What we saw', '- Calls were answered sooner']);
  await expect.poll(async () => (await elements(9))[0]?.text).toBe('What we ask');
});

test('a chart added while words are typed goes beside them, not over them', async ({ page }) => {
  await open(page, 7);
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('Waits');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Calls wait an hour');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Letters wait a week');
  await page.keyboard.press('Alt+c');
  await expect.poll(async () => (await elements(8)).some((e) => e.type === 'chart')).toBe(true);
  const now = await elements(8);
  expect(now.map((e) => e.text).join()).toContain('Letters wait a week');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  const chart = now.find((e) => e.type === 'chart')!;
  const place = async (selector: string) =>
    (await page.locator(`.dk-stage g[data-id="${selector}`).first().boundingBox())!;
  const [words, plot] = [await place('e-main"] text'), await place(`${chart.id}"]`)];
  const apart =
    plot.x >= words.x + words.width ||
    plot.y >= words.y + words.height ||
    plot.y + plot.height <= words.y;
  expect(apart, JSON.stringify([words, plot])).toBe(true);
});

test('the end of a line stays where it is dropped, over an empty box too', async ({ page }) => {
  await open(page, 7);
  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-stage g[data-id="e-main"]').first()).toBeVisible();
  await page.keyboard.press('Alt+l');
  const end = page.locator('.dk-end[data-end="to"]');
  await expect(end).toBeVisible();
  const at = (await end.boundingBox())!;
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
  await page.mouse.move(at.x + 60, at.y + 60);
  await page.mouse.move(at.x + 120, at.y + 90);
  await page.mouse.up();
  const line = async () => (await elements(8)).find((e) => e.type === 'connector');
  await expect.poll(async () => (await line())?.to?.y).toBeGreaterThan(4);
  expect((await line())!.to!.element).toBeUndefined();

  // A new icon keeps off it.
  await page.keyboard.press('Escape');
  await page.keyboard.press('Alt+i');
  await page.keyboard.type('phone');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await elements(8)).some((e) => e.type === 'icon')).toBe(true);
  const { from, to } = (await line())!;
  const icon = (await elements(8)).find((e) => e.type === 'icon')!.box!;
  for (let t = 0; t <= 1; t += 0.05) {
    const [x, y] = [from!.x! + (to!.x! - from!.x!) * t, from!.y! + (to!.y! - from!.y!) * t];
    const on = x > icon.x && x < icon.x + icon.w && y > icon.y && y < icon.y + icon.h;
    expect(on).toBe(false);
  }
});

test('the arrows of the bar go through every suggestion, also those on one slide', async ({
  page,
}) => {
  const slide = (await elements(2)).filter((e) => typeof e.text === 'string');
  await engine.tool('set_mode', { ...deck, mode: 'suggest' });
  for (const [e, reason] of [
    [slide[0]!, 'Say it in fewer words'],
    [slide[1]!, 'Match the title'],
  ] as const)
    await engine.tool('edit_slide', {
      ...deck,
      slide: 2,
      reason,
      set: [{ ...e, text: 'Plainer' }],
    });
  await open(page, 1);
  const bar = page.getByRole('toolbar', { name: 'Review suggestions' });
  const card = page.locator('[data-change][data-meant]');
  const next = bar.getByRole('button', { name: 'Next suggestion' });
  await expect(bar).toContainText('2 suggestions');
  await next.click();
  await expect(page.locator('.dk-thumb').nth(1)).toHaveAttribute('aria-current', 'true');
  await expect(bar).toContainText('1 of 2 suggestions');
  await expect(card).toContainText('Say it in fewer words');
  await next.click();
  await expect(bar).toContainText('2 of 2 suggestions');
  await expect(card).toHaveCount(1);
  await expect(card).toContainText('Match the title');
  await expect(page.locator('.dk-mark[data-meant]')).toHaveCount(1);
  await next.click();
  await expect(card).toContainText('Say it in fewer words');
  await bar.getByRole('button', { name: 'Previous suggestion' }).click();
  await expect(card).toContainText('Match the title');
});

test('a color picked in the side panel leaves the next press and the keys to the slide', async ({
  page,
}) => {
  await engine.tool('set_mode', { ...deck, mode: 'direct' });
  const at = (id: string, x: number) => ({
    id,
    type: 'shape',
    shape: 'rect',
    text: '',
    box: { x, y: 5, w: 2, h: 1 },
  });
  await engine.tool('edit_slide', { ...deck, slide: 7, set: [at('one', 1), at('two', 5)] });
  await open(page, 7);
  const thing = (id: string) => page.locator(`.dk-stage g[data-id="${id}"]`).first();
  const element = async (id: string) =>
    (await elements(7)).find((e) => e.id === id) as Element & { style?: { fill?: string } };
  await thing('one').click({ force: true });
  const fill = async () => (await element('one')).style?.fill;
  for (const [opener, name, value] of [
    [
      page.getByRole('complementary').getByRole('button', { name: /^Fill/ }),
      'Series 2',
      'series-2',
    ],
    [page.getByRole('toolbar').getByRole('button', { name: 'Fill color' }), 'Series 5', 'series-5'],
  ] as const) {
    await opener.click();
    const color = page.getByRole('dialog').getByRole('radio', { name });
    await color.click({ force: true });
    await expect(color).toHaveCount(0);
    await expect.poll(fill).toBe(value);
  }
  await thing('one').click({ force: true });
  await page.keyboard.type('Pilot');
  await page.keyboard.press('Escape');
  await expect.poll(async () => (await element('one')).text).toBe('Pilot');
  await thing('two').click({ force: true });
  await page.keyboard.press('ArrowRight');
  await expect.poll(async () => (await element('two')).box?.x).toBeGreaterThan(5);
});

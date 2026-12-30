import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('nothing is fetched from anywhere but the engine, and the page forbids it', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  const { origin, pathname } = new URL(link);
  expect(pathname).toBe('/k/deck/');
  const outside: string[] = [];
  const refused: string[] = [];
  // Files asked for outside the deck's own page: on another canvas's port they are not there.
  const astray: string[] = [];
  const watch = (on: Page) => {
    on.on('request', (r) => {
      const url = new URL(r.url());
      if (/^https?:$/.test(url.protocol) && url.origin !== origin) outside.push(r.url());
      else if (/^https?:$/.test(url.protocol) && !/^\/(k\/deck|api)\//.test(url.pathname))
        astray.push(url.pathname);
    });
    on.on('websocket', (w) => {
      if (new URL(w.url()).host !== new URL(origin).host) outside.push(w.url());
    });
    on.on('console', (m) => {
      if (/Content Security Policy/.test(m.text())) refused.push(m.text());
    });
  };
  watch(page);
  page.on('popup', watch);
  const response = await page.goto(link);
  const rules = new Map(
    response!
      .headers()
      ['content-security-policy']!.split(';')
      .map((rule) => rule.trim().split(/ (.*)/s) as [string, string]),
  );
  expect(rules.get('default-src')).toBe("'self'");
  expect(rules.get('connect-src')).toBe("'self'");
  for (const [name, sources] of rules)
    expect(`${name} ${sources}`).not.toMatch(/https?:|wss?:|\*|'unsafe-eval'/);

  // Every slide, the icons, the command menu, and both presenting windows.
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  for (const thumb of await page.locator('.dk-thumb').all()) await thumb.click();
  await page.keyboard.press('Alt+i');
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.keyboard.press('Escape');
  const [view] = await Promise.all([
    page.waitForEvent('popup'),
    page.keyboard.press('Alt+Shift+S'),
  ]);
  await expect(view.locator('.dk-presenter-now .dk-slide svg')).toBeVisible();

  // The page's and the slides' fonts came with the plugin.
  const fonts = await page.evaluate(async () => {
    await document.fonts.ready;
    return [...document.fonts].filter((f) => f.status === 'loaded').length;
  });
  expect(fonts).toBeGreaterThan(0);
  expect(outside).toEqual([]);
  expect(astray).toEqual([]);
  expect(refused).toEqual([]);
});

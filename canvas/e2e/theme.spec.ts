import { expect, test } from '@playwright/test';
import { Engine } from './engine';

test('the chrome follows the system’s light or dark; the slide keeps its own colours', async ({
  page,
}) => {
  const engine = await Engine.start();
  try {
    const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
    await page.emulateMedia({ colorScheme: 'light' });
    await page.goto(link);
    const slide = page.locator('.dk-stage .dk-slide').first();
    await expect(slide.locator('svg')).toBeVisible();
    const chrome = () =>
      page.evaluate(() => {
        const paint = document.createElement('canvas').getContext('2d')!;
        paint.fillStyle = getComputedStyle(document.body).backgroundColor;
        paint.fillRect(0, 0, 1, 1);
        const [r, g, b] = paint.getImageData(0, 0, 1, 1).data;
        return (r! + g! + b!) / 3;
      });
    expect(await chrome()).toBeGreaterThan(200);
    const light = await slide.locator('svg').screenshot();

    await page.emulateMedia({ colorScheme: 'dark' });
    await expect.poll(chrome).toBeLessThan(60);
    expect((await slide.locator('svg').screenshot()).equals(light)).toBe(true);

    // Words being typed on the slide keep the pack's colour, not the chrome's.
    await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
    await expect(page.getByRole('textbox', { name: 'Text' })).toHaveCSS('color', 'rgb(31, 31, 28)');
  } finally {
    await engine.stop();
  }
});

import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const path = 'sample.deck';

test('the slide and element Claude works on are outlined, with one status line', async ({
  page,
}) => {
  await engine.tool('set_mode', { path, mode: 'direct' });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  const status = page.locator('.dc-status-claude');
  await expect(status).toHaveText('');

  await engine.tool('edit_slide', {
    path,
    slide: 2,
    set: [{ id: 'e-title', zone: 'title', type: 'text', text: 'Claims wait nine days' }],
  });
  await expect(status).toContainText('Editing slide 2');
  await expect(page.getByRole('button', { name: 'Slide 2, The AI is working here' })).toBeVisible();
  // It is not on the slide that is open, and Claude never moves the person to another.
  await expect(page.locator('.dk-claude')).toHaveCount(0);
  await expect(page.locator('.dk-thumb').first()).toHaveAttribute('aria-current', 'true');
  await expect(page.getByRole('status', { name: 'What changed' })).toHaveText(
    'The AI changed slide 2.',
  );
  await page.locator('.dk-thumb').nth(1).click();
  const outline = page.locator('.dk-claude');
  await expect(outline).toHaveCount(1);
  // It holds still: the words in the status bar say that work goes on.
  await expect(outline).toHaveCSS('animation-name', 'none');
  const title = (await page.locator('.dk-stage g[data-id="e-title"]').boundingBox())!;
  const drawn = (await outline.boundingBox())!;
  expect(Math.abs(drawn.x - title.x)).toBeLessThan(80);
  expect(drawn.height).toBeLessThan(200);

  // Looking at a slide outlines the whole of it.
  await engine.tool('read_slide', { path, slide: 2 });
  await expect(status).toContainText('Reading slide 2');
  await expect
    .poll(async () => Math.round((await outline.boundingBox())!.width))
    .toBe(Math.round((await page.locator('.dk-stage .dk-slide').boundingBox())!.width));

  // A suggestion is said to be one.
  await engine.tool('edit_slide', {
    path,
    slide: 4,
    mode: 'suggest',
    reason: 'Shorter',
    remove: ['e-title'],
  });
  await expect(page.getByRole('status', { name: 'What changed' })).toHaveText(
    'The AI suggests a change to slide 4.',
    { timeout: 10_000 },
  );
  await page.locator('.dk-thumb').nth(3).click();
  await expect(outline).toHaveCount(1);

  // Claude has gone when it has not used the deck for a while.
  await expect(status).toHaveText('', { timeout: 12_000 });
  await expect(outline).toHaveCount(0);
});

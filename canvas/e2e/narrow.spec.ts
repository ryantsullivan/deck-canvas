import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('on a narrow window the details open over the slide', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 700 });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const slide = page.locator('.dk-stage .dk-slide');
  await expect(slide.locator('svg')).toBeVisible();
  // The slide has the room the rail had.
  expect((await slide.boundingBox())!.width).toBeGreaterThan(500);
  const panel = page.getByRole('region', { name: 'Details' });
  await expect(panel).toBeHidden();

  const toggle = page.locator('.dc-panel-toggle');
  await expect(toggle).toHaveAccessibleName('Details');
  await toggle.click();
  await expect(panel).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expect(toggle).toBeFocused();

  // Words leave the buttons before the title is cut short, and the buttons keep their names.
  await page.setViewportSize({ width: 720, height: 700 });
  const title = page.getByRole('textbox', { name: 'Deck title' });
  await expect(page.locator('.dc-topbar')).toHaveAttribute('data-fold', /words/);
  expect(await title.evaluate((e) => e.clientWidth)).toBeGreaterThan(120);
  await expect(page.getByRole('button', { name: 'Export' })).toBeVisible();
  await page.setViewportSize({ width: 1024, height: 700 });
  await expect(toggle).toBeVisible();
  expect((await slide.boundingBox())!.width).toBeGreaterThan(700);
  await page.setViewportSize({ width: 800, height: 700 });

  // Widened and narrowed again, it does not come back by itself and take the keys.
  await toggle.click();
  await page.setViewportSize({ width: 1300, height: 700 });
  await expect(page.locator('.dc-side-panel')).toHaveAttribute('data-mode', 'rail');
  await expect(toggle).toHaveCount(0);
  await page.setViewportSize({ width: 800, height: 700 });
  await expect(toggle).toBeVisible();
  await expect(panel).toBeHidden();

  // A press beside it closes it, and does what it is for.
  await toggle.click();
  await expect(panel).toBeVisible();
  await page.locator('.dk-thumb').nth(1).click();
  await expect(panel).toBeHidden();
  await expect(page.locator('.dk-thumb').nth(1)).toHaveAttribute('aria-current', 'true');
  await page.locator('.dk-thumb').first().click();

  // The bar over the selection takes no focus, so the slide has the keys after a press on it.
  await page.locator('.dk-thumb').nth(1).click();
  await page.locator('.dk-stage g[data-id="e-body"]').first().click({ force: true });
  const bold = page.getByRole('toolbar').getByRole('button', { name: 'Bold' });
  await expect(bold).toBeVisible();
  await toggle.click();
  await expect(panel).toBeVisible();
  await bold.click();
  await expect(panel).toBeHidden();
  await expect(page.locator('.dk-catch')).toBeFocused();
  await page.locator('.dk-thumb').first().click();

  // A key for something in it opens it.
  await page.keyboard.press('Alt+a');
  await expect(panel.getByRole('textbox', { name: 'Question for the AI' })).toBeFocused();
  await page.keyboard.type('Is this the right order?');
  await panel.getByRole('button', { name: 'Ask AI' }).last().click();
  await panel.getByRole('button', { name: 'Close details' }).click();
  await expect(toggle).toContainText('1');

  // A question already begun is gone on with, wherever the keyboard went in between.
  await toggle.click();
  await page.keyboard.press('Alt+a');
  await page.keyboard.type('And ');
  await panel.getByRole('button', { name: 'Close details' }).click();
  await page.keyboard.press('Alt+a');
  await expect(panel.getByRole('textbox', { name: 'Question for the AI' })).toBeFocused();
  await page.keyboard.press('Escape');
  await panel.getByRole('button', { name: 'Close details' }).click();

  // The command menu reaches a field in it too, and Escape there goes back to the slide.
  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Control+k');
  await page.keyboard.type('Properties');
  await page.keyboard.press('Enter');
  await expect(panel.locator('.dk-properties :focus')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await expect(page.locator('.dk-catch')).toBeFocused();

  // What the page has to say shows with the panel closed.
  await page.route('**/api/deck/**', (route) =>
    route.request().method() === 'POST' ? route.abort() : route.fallback(),
  );
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.items.add(new File(['x'], 'a.png', { type: 'image/png' }));
    document
      .querySelector('.dk-overlay')!
      .dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true }));
  });
  await expect(page.locator('.dk-page-notes [role="status"]')).toBeVisible();
  await expect(page.locator('.dk-page-notes [role="status"]')).not.toBeEmpty();

  // Nothing sticks out sideways, on a phone either, with every button the bar can have.
  await engine.tool('set_notes', { path: 'sample.deck', slide: 1, notes: 'Pause here.' });
  for (const width of [800, 480, 375]) {
    await page.setViewportSize({ width, height: 700 });
    // The bar over the selection moves with the window in the frame after it.
    const over = () =>
      page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
    await expect.poll(over, { message: `at ${width} pixels` }).toBe(0);
    // There the slides are a strip to scroll sideways.
    if (width <= 640) continue;
    const rail = await page
      .locator('.dc-rail-left')
      .evaluate((rail) => rail.scrollWidth - rail.clientWidth);
    expect(rail, `the slides at ${width} pixels`).toBe(0);
  }

  // On a wide window it is a rail again, with the same content.
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(toggle).toHaveCount(0);
  await expect(page.getByText('Is this the right order?')).toBeVisible();
});

test('the way to the details never lies on the speaker notes', async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 450 });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
  await page.keyboard.press('Alt+Shift+N');
  const notes = page.locator('.dk-notes-field');
  await expect(notes).toBeVisible();
  for (const width of [1100, 720, 480]) {
    await page.setViewportSize({ width, height: 450 });
    const field = (await notes.boundingBox())!;
    const toggle = (await page.locator('.dc-panel-toggle').boundingBox())!;
    const over = field.x + field.width > toggle.x && field.y + field.height > toggle.y;
    expect(over && field.y < toggle.y + toggle.height, `at ${width} pixels`).toBe(false);
  }
});

test('Tab stops once in the slide strip, and the arrows go through it', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const thumbs = page.locator('.dk-thumb');
  await expect(thumbs).toHaveCount(7);
  await thumbs.first().focus();
  await page.keyboard.press('ArrowDown');
  await expect(thumbs.nth(1)).toBeFocused();
  await expect(page.getByText('Slide 2 of 7')).toBeVisible();
  await page.keyboard.press('End');
  await expect(thumbs.nth(6)).toBeFocused();
  await expect(page.locator('.dk-thumb[tabindex="0"]')).toHaveCount(1);
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Actions for slide 7' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'New slide', exact: true })).toBeFocused();
});

test('in a narrow window the slides are a strip under the open one, which has the width', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 800 });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const slide = page.locator('.dk-editor');
  await expect(slide.locator('.dk-slide svg')).toBeVisible();
  const at = (await slide.boundingBox())!;
  expect(at.width).toBeGreaterThan(350);
  const thumbs = page.locator('.dk-thumb');
  expect((await thumbs.first().boundingBox())!.y).toBeGreaterThan(at.y + at.height);

  // The toolbar stands clear of the slide.
  await page.locator('.dk-stage g[data-id="e-title"]').first().click({ force: true });
  const bar = (await page.locator('.dk-bar').boundingBox())!;
  expect(bar.y + bar.height).toBeLessThanOrEqual(at.y);

  // The arrows go along the strip, which keeps the open slide clear of the buttons at its end.
  await thumbs.first().focus();
  await page.keyboard.press('ArrowRight');
  await expect(thumbs.nth(1)).toBeFocused();
  await page.keyboard.press('End');
  await expect(thumbs.nth(6)).toBeFocused();
  const last = (await thumbs.nth(6).boundingBox())!;
  const add = (await page.getByRole('button', { name: 'New slide', exact: true }).boundingBox())!;
  expect(last.x + last.width).toBeLessThanOrEqual(add.x + 1);

  // A slide dragged along it lands beside the one it is dropped on.
  const first = await thumbs.nth(5).getAttribute('aria-current');
  expect(first).toBeNull();
  const order = async () =>
    (
      await engine.tool<{ slides: { id: string }[] }>('read_deck', { path: 'sample.deck' })
    ).slides.map((s) => s.id);
  const before = await order();
  const box = (await thumbs.nth(5).boundingBox())!;
  await thumbs.nth(6).dragTo(thumbs.nth(5), { targetPosition: { x: 4, y: box.height / 2 } });
  await expect.poll(order).toEqual([...before.slice(0, 5), before[6]!, before[5]!]);
});

test('at twice the size, the bar of suggestions is clear of the buttons under the slides', async ({
  page,
}) => {
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 2,
    reason: 'Shorter',
    set: [{ id: 'e-body', type: 'text', zone: 'main', text: 'Claims wait' }],
  });
  await page.setViewportSize({ width: 720, height: 450 });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(1).click();
  await expect(page.getByRole('button', { name: 'Compare' })).toBeVisible();
  for (const width of [650, 720, 880]) {
    await page.setViewportSize({ width, height: 450 });
    const bar = (await page.locator('.dc-review-bar').boundingBox())!;
    const buttons = (await page.locator('.dk-new-slide').boundingBox())!;
    expect(bar.x).toBeGreaterThanOrEqual(buttons.x + buttons.width);
    expect(bar.x + bar.width).toBeLessThanOrEqual(width);
  }
});

test('at a very high zoom the slide keeps its size and the page scrolls', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 225 });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const slide = page.locator('.dk-stage .dk-slide');
  await expect(slide.locator('svg')).toBeVisible();
  await page.keyboard.press('Alt+Shift+N');
  const notes = page.getByRole('textbox', { name: 'Speaker notes' });
  await expect(notes).toBeFocused();
  expect((await slide.boundingBox())!.width).toBeGreaterThan(300);
  const [written, list] = [(await notes.boundingBox())!, page.locator('.dk-filmstrip')];
  expect((await list.boundingBox())!.y).toBeGreaterThanOrEqual(written.y + written.height);
});

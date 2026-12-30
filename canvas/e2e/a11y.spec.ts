import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const path = 'sample.deck';

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg').first()).toBeVisible();
}

for (const colorScheme of ['light', 'dark'] as const)
  test(`axe finds nothing wrong anywhere, in the ${colorScheme} theme`, async ({ page }) => {
    test.setTimeout(120_000);
    await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
    await page.setViewportSize({ width: 1440, height: 900 });
    const found: string[] = [];
    const check = async (where: string, on = page) => {
      const { violations } = await new AxeBuilder({ page: on })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      for (const v of violations)
        found.push(`${where}: ${v.id}, ${v.nodes.map((n) => n.target.join(' ')).join(' | ')}`);
    };

    // Everything Claude can put beside the slides: suggestions, a comment thread and a tweak.
    await engine.tool('edit_slide', {
      path,
      slide: 2,
      mode: 'suggest',
      reason: 'Shorter',
      set: [{ id: 'e-title', zone: 'title', type: 'text', text: 'Shorter waits' }],
    });
    await engine.tool('add_tweak', {
      path,
      label: 'Title size',
      control: { kind: 'slider', min: 20, max: 40, unit: 'pt' },
      binds: [{ slides: ['s-why', 's-hours'], zone: 'title', prop: 'style.size' }],
    });
    await open(page);
    await check('the canvas');
    await page.locator('.dk-thumb').nth(1).click();
    await expect(page.locator('.dk-stage .dk-slide svg')).toHaveCount(2);
    await check('a suggestion');
    await page.locator('.dk-thumb').first().click();

    const rail = page.getByRole('complementary', { name: 'Properties, comments and suggestions' });
    const pick = (id: string) =>
      page.locator(`.dk-stage g[data-id="${id}"]`).first().click({ force: true });
    await pick('e-title');
    await expect(page.getByRole('region', { name: 'Properties' })).toBeVisible();
    await check('properties');
    await rail.getByRole('button', { name: 'Comment', exact: true }).click();
    await rail.getByRole('textbox', { name: 'Comment' }).fill('Could this be shorter?');
    await check('a comment being written');
    await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
    await expect(rail.getByText('Could this be shorter?')).toBeVisible();
    await check('a comment thread');
    await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
    await expect(page.getByRole('textbox', { name: 'Text' })).toBeVisible();
    await check('text being typed');
    await page.keyboard.press('Escape');

    for (const [name, keys, role] of [
      ['the command menu', 'Control+k', 'dialog'],
      ['the keyboard shortcuts', 'Control+/', 'dialog'],
      ['the icons', 'Alt+i', 'dialog'],
      ['the layouts', 'Alt+Shift+E', 'dialog'],
      ['the brand packs', 'Alt+Shift+F', 'dialog'],
    ] as const) {
      await page.keyboard.press(keys);
      await expect(page.getByRole(role)).toBeVisible();
      await check(name);
      await page.keyboard.press('Escape');
      await expect(page.getByRole(role)).toHaveCount(0);
    }
    await page.locator('.dk-thumb').nth(2).click();
    await page.locator('.dk-stage g[data-id="e-chart"]').first().click({ force: true });
    await page.getByRole('button', { name: /^Chart, / }).click();
    await expect(page.getByRole('menu')).toBeVisible();
    await check('the kinds of chart');
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Insert' }).click();
    await expect(page.getByRole('menu')).toBeVisible();
    await check('the insert menu');
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Export', exact: true }).click();
    await expect(page.getByRole('menu')).toBeVisible();
    await check('the export menu');
    await page.getByRole('menuitem', { name: /^Export as a web page/ }).click();
    const card = page.getByRole('region', { name: 'Export' });
    await expect(card.getByRole('heading', { name: 'Before you share it' })).toBeVisible();
    await check('a finished export');
    await card.getByRole('button', { name: 'Close' }).click();

    await page.keyboard.press('Alt+Shift+N');
    await expect(page.getByRole('textbox', { name: /notes/i })).toBeVisible();
    await check('speaker notes');
    await page.keyboard.press('Alt+Shift+N');
    await page.locator('.dk-thumb').nth(2).click();
    await page.locator('.dk-stage g[data-id="e-chart"]').first().dblclick({ force: true });
    await expect(page.getByRole('region', { name: 'Data', exact: true })).toBeVisible();
    await check('the data grid');
    await page.keyboard.press('Escape');

    await page.locator('.dk-thumb').nth(3).focus();
    await page.keyboard.press('Alt+s');
    const actions = page.getByRole('main').getByRole('button', { name: 'Actions for slide 3' });
    await expect(actions).toBeVisible();
    await check('the storyline');
    await actions.click();
    await expect(page.getByRole('menu')).toBeVisible();
    await check('a menu in the storyline');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Alt+s');

    const [view] = await Promise.all([
      page.waitForEvent('popup'),
      page.keyboard.press('Alt+Shift+S'),
    ]);
    await expect(view.locator('.dk-presenter-now .dk-slide')).toBeVisible();
    await check('the presenter view', view);
    await check('the slides on screen');
    await view.close();
    await page.keyboard.press('Escape');

    engine.crash();
    await expect(page.locator('.dc-connection')).toHaveText('Offline');
    await check('the canvas offline');
    expect(found).toEqual([]);
  });

test('the keyboard reaches everything on a slide, and leaves it again', async ({ page }) => {
  await open(page);
  const thumb = page.locator('.dk-thumb').first();
  await expect(thumb).toHaveAccessibleName('Slide 1: Faster claims at Larkspur Mutual');
  const stage = page.getByRole('application');
  await expect(stage).toHaveAccessibleName('Slide 1 of 7, editable');
  const aloud = page.getByRole('status', { name: 'What changed' });
  await stage.focus();
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-title');
  await expect(aloud).toHaveText('Title: Faster claims at Larkspur Mutual, 1 of 2');
  await expect(stage).toHaveAccessibleName(
    'Title: Faster claims at Larkspur Mutual, on Slide 1 of 7',
  );
  await page.keyboard.press('Tab');
  await expect(aloud).toContainText(', 2 of 2');
  await expect(stage).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(aloud).toContainText(', 1 of 2');
  // Enter types in it, as it does after a click.
  await page.keyboard.press('Enter');
  await expect(page.getByRole('textbox', { name: 'Text' })).toBeFocused();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Tab');
  await expect(aloud).toContainText(', 2 of 2');
  await page.keyboard.press('Tab');
  await expect(stage).not.toBeFocused();
  // What was selected stays so, for the properties beside it, and the way through starts again.
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await stage.focus();
  await page.keyboard.press('Tab');
  await expect(aloud).toContainText(', 1 of 2');
  // The same words are said again when the same thing is selected again.
  const said = await aloud.locator('span').elementHandle();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await expect(aloud).toContainText(', 1 of 2');
  expect(await said!.evaluate((e) => e.isConnected)).toBe(false);
});

test('Claude’s edits are said once, without taking the focus', async ({ page }) => {
  await engine.tool('set_mode', { path, mode: 'direct' });
  await open(page);
  const thumb = page.locator('.dk-thumb').first();
  await thumb.focus();
  const aloud = page.getByRole('status', { name: 'What changed' });
  // Every message of the live region, as a screen reader would hear them.
  await aloud.evaluate((region) => {
    const heard: string[] = [];
    Object.assign(window, { heard });
    new MutationObserver(() => region.textContent && heard.push(region.textContent)).observe(
      region,
      { childList: true, characterData: true, subtree: true },
    );
  });
  for (const text of ['Claims wait', 'Claims wait nine', 'Claims wait nine days'])
    await engine.tool('edit_slide', {
      path,
      slide: 2,
      set: [{ id: 'e-title', zone: 'title', type: 'text', text }],
    });
  await expect(aloud).toHaveText('The AI changed slide 2.');
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => (window as unknown as { heard: string[] }).heard)).toEqual([
    'The AI changed slide 2.',
  ]);
  await expect(thumb).toBeFocused();
});

test('nothing moves for someone who asked for less motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await open(page);
  await engine.tool('read_slide', { path, slide: 1 });
  await expect(page.locator('.dk-claude')).toHaveCount(1);
  /** What is moving now, by the element it moves. */
  const moving = () =>
    page.evaluate(() =>
      document
        .getAnimations()
        .filter((a) => a.playState === 'running')
        .filter((a) => Number(a.effect?.getComputedTiming().activeDuration) > 1)
        .map((a) => (a.effect as KeyframeEffect).target?.className),
    );
  expect(await moving()).toEqual([]);
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog')).toBeVisible();
  expect(await moving()).toEqual([]);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+Shift+Enter');
  await expect(page.locator('.dk-show-slide[data-state="on"]')).toBeVisible();
  await page.keyboard.press('ArrowRight');
  expect(await moving()).toEqual([]);
});

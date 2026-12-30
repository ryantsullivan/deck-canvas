import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';
import { emphasise } from '../src/markup';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

interface Element {
  id: string;
  type: string;
  box?: { x: number; y: number; w: number; h: number };
  style?: Record<string, unknown>;
  [field: string]: unknown;
}

const element = async (n: number, id: string) =>
  (
    await engine.tool<{ slide: { elements: Element[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements.find((e) => e.id === id);

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

const press = (page: Page, id: string, modifiers: 'Shift'[] = []) =>
  page.locator(`.dk-stage g[data-id="${id}"]`).first().click({ force: true, modifiers });

test('the panel sets the look from the pack and the place in inches', async ({ page }) => {
  await open(page, 5);
  const panel = page.getByRole('region', { name: 'Properties' });
  await expect(panel).toHaveCount(0);
  await press(page, 'e-a');
  await expect(panel.getByRole('heading')).toHaveText('Shape');

  // Colours are the pack's, by name, and nothing else.
  const fill = panel.getByRole('button', { name: /^Fill/ });
  const colors = page.getByRole('dialog', { name: 'Fill' });
  const choose = async (name: string) => {
    await fill.click();
    await colors.getByRole('radio', { name }).click({ force: true });
    await expect(colors).toHaveCount(0);
  };
  await expect(fill).toHaveAccessibleName('Fill: Accent');
  await fill.click();
  await expect(colors.getByRole('radio', { name: 'Accent' })).toBeChecked();
  // A colour the pack has under two names is there once.
  await expect(colors.getByRole('radio', { name: 'Series 1' })).toHaveCount(0);
  // The keys start at the chosen one.
  await expect(colors.getByRole('radio', { name: 'Accent' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(fill).toBeFocused();
  await choose('Series 2');
  await expect.poll(async () => (await element(5, 'e-a'))?.style?.fill).toBe('series-2');
  // The keys that run commands still work from there.
  await page.keyboard.press('Control+z');
  await expect(fill).toHaveAccessibleName('Fill: Accent');

  // The open list has the keys to itself; closing it stays in the panel.
  const size = panel.getByRole('combobox', { name: 'Size' });
  await size.press('Enter');
  await page.keyboard.press('Escape');
  await expect(size).toBeFocused();
  await panel.getByRole('combobox', { name: 'Size' }).selectOption('body-sm');
  await panel.getByRole('radio', { name: 'Right' }).check({ force: true });
  await expect
    .poll(async () => (await element(5, 'e-a'))?.style)
    .toMatchObject({ size: 'body-sm', align: 'right' });
  await panel.getByRole('combobox', { name: 'Size' }).selectOption('layout');
  await expect.poll(async () => (await element(5, 'e-a'))?.style?.size).toBeUndefined();

  const x = panel.getByRole('textbox', { name: 'X, in inches' });
  await x.fill('1.5');
  await x.press('Enter');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(1.5);
  await x.press('ArrowUp');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(1.625);
  // Steps in quick succession undo together.
  await x.press('ArrowUp');
  await x.press('ArrowUp');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(1.875);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBeLessThan(1.7);
  await x.fill('99');
  await x.press('Enter');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBeCloseTo(13.333 - 3.6, 3);

  // A step starts from what is typed, and pressing another element saves what was typed for this one.
  await x.fill('4');
  await x.press('ArrowUp');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(4.125);
  await x.fill('2');
  await press(page, 'e-c');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(2);
  expect((await element(5, 'e-c'))?.box?.x).toBe(8.2);
  // Dragged with a number still in the field, it moves on from there.
  await press(page, 'e-a');
  await x.fill('3');
  const at = (await page.locator('.dk-stage g[data-id="e-a"]').first().boundingBox())!;
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
  await page.keyboard.down('Control');
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2 + 40, { steps: 3 });
  await page.mouse.up();
  await page.keyboard.up('Control');
  await expect.poll(async () => (await element(5, 'e-a'))?.box?.x).toBe(3);
  await press(page, 'e-c');
  await panel.getByRole('textbox', { name: 'Width, in inches' }).fill('99');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await element(5, 'e-c'))?.box?.w).toBe(13.333);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await element(5, 'e-c'))?.box?.w).toBe(3.6);

  // Escape gives up what was typed.
  await press(page, 'e-c');
  await panel.getByRole('textbox', { name: 'X, in inches' }).fill('1');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await page.waitForTimeout(300);
  expect((await element(5, 'e-c'))?.box?.x).toBe(8.2);

  // Text sits left and a shape in the middle until the person says so.
  await press(page, 'e-title');
  await press(page, 'e-b', ['Shift']);
  const align = panel.getByRole('radiogroup', { name: 'Across' });
  await expect(align.getByRole('radio', { checked: true })).toHaveCount(0);
  await align.getByRole('radio', { name: 'Center' }).check({ force: true });
  await expect.poll(async () => (await element(5, 'e-title'))?.style?.align).toBe('center');

  // Several at once: what differs says so, and one choice sets them all.
  await press(page, 'e-b');
  await press(page, 'e-c', ['Shift']);
  await expect(panel.getByRole('heading')).toHaveText('2 elements');
  await expect(fill).toHaveAccessibleName('Fill: Mixed');
  await choose('Muted');
  await expect.poll(async () => (await element(5, 'e-b'))?.style?.fill).toBe('muted');
  expect((await element(5, 'e-c'))?.style).toMatchObject({ fill: 'muted', line: 'structure' });

  // Lines have ends and a path; the panel opens from the keyboard.
  await page.keyboard.press('Alt+l');
  await expect(panel.getByRole('heading')).toHaveText('Line');
  await page.keyboard.press('Alt+Enter');
  await expect(panel.getByRole('combobox', { name: 'From' })).toBeFocused();
  await panel.getByRole('combobox', { name: 'Arrow' }).selectOption('both');
  await panel.getByRole('combobox', { name: 'Dash' }).selectOption('dash');
  const line = await page.locator('.dk-selection').getAttribute('data-element');
  await expect
    .poll(() => element(5, line!))
    .toMatchObject({ arrow: 'both', style: { dash: 'dash' } });
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
});

test('words are made semibold and plain again, whatever is marked already', () => {
  /** Toggle the words between the bars, and show where they end up. */
  const toggle = (marked: string) => {
    const [from, to] = [marked.indexOf('|'), marked.lastIndexOf('|') - 1];
    const out = emphasise(marked.replaceAll('|', ''), from, to);
    return `${out.value.slice(0, out.from)}|${out.value.slice(out.from, out.to)}|${out.value.slice(out.to)}`;
  };
  expect(toggle('in |nine| days')).toBe('in **|nine|** days');
  expect(toggle('in **|nine|** days')).toBe('in |nine| days');
  expect(toggle('|**nine**|')).toBe('|nine|');
  expect(toggle('**|one| two**')).toBe('|one|** two**');
  expect(toggle('|one **two|**')).toBe('**|one two|**');
  expect(toggle('|one\n- two|')).toBe('**|one**\n- **two|**');
  // Asterisks that are only text would pair with the new marks, so the line stays as it is.
  expect(toggle('a ** |b|')).toBe('a ** |b|');
  expect(emphasise('one', 1, 1)).toEqual({ value: 'one', from: 1, to: 1 });
});

test('the panel says how a zone sets text that sets nothing itself', async ({ page }) => {
  const { slide } = await engine.tool<{ slide: string }>('build_slide', {
    path: 'sample.deck',
    layout: 'exhibit-band',
    elements: [{ id: 'e-band', type: 'text', zone: 'band', text: 'Extend the pilot now' }],
  });
  const outline = await engine.tool<{ slides: { id: string }[] }>('read_deck', {
    path: 'sample.deck',
  });
  await open(page, outline.slides.findIndex((s) => s.id === slide) + 1);
  await press(page, 'e-band');
  const panel = page.getByRole('region', { name: 'Properties' });
  await expect(panel.getByRole('radio', { name: 'Middle' })).toBeChecked();
  await expect(panel.getByRole('combobox', { name: 'Size' })).toContainText(/layout, \d+/);
});

import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const path = 'sample.deck';
const knob = (page: Page, name: string) =>
  page.getByRole('region', { name: 'Tweaks' }).getByLabel(name, { exact: true });
const sizes = async () => {
  const out: unknown[] = [];
  for (const slide of [2, 3]) {
    const read = await engine.tool<{
      slide: { elements: { zone?: string; style?: { size?: unknown } }[] };
    }>('read_slide', { path, slide });
    out.push(read.slide.elements.find((e) => e.zone === 'title')?.style?.size);
  }
  return out;
};

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

test('a slider Claude made moves every slide it binds, and one drag undoes at once', async ({
  page,
}) => {
  await open(page);
  await expect(page.getByRole('region', { name: 'Tweaks' })).toHaveCount(0);
  await engine.tool('add_tweak', {
    path,
    label: 'Title size',
    control: { kind: 'slider', min: 20, max: 40, unit: 'pt' },
    binds: [{ slides: ['s-why', 's-hours'], zone: 'title', prop: 'style.size' }],
  });
  const slider = knob(page, 'Title size');
  await expect(page.locator('.dk-knob')).toContainText('On 2 slides');
  await page.locator('.dk-thumb').nth(1).click();

  // The titles take the layout's size, which the slider does not pretend to know.
  await expect(page.locator('.dk-knob output')).toHaveText('Not set');
  await slider.focus();
  await page.keyboard.press('Home');
  await expect.poll(sizes).toEqual([20, 20]);
  await page.keyboard.press('Control+z');
  await expect.poll(sizes).toEqual([undefined, undefined]);

  const box = (await slider.boundingBox())!;
  const at = (part: number) => [box.x + box.width * part, box.y + box.height / 2] as const;
  await page.mouse.move(...at(0.02));
  await page.mouse.down();
  await page.mouse.move(...at(0.3), { steps: 4 });
  // Longer than edits in quick succession are joined.
  await page.waitForTimeout(1100);
  await page.mouse.move(...at(0.5), { steps: 4 });
  await page.mouse.up();
  await expect(slider).toHaveValue('30');
  await expect(page.locator('.dk-knob output')).toHaveText('30 pt');
  await expect.poll(sizes).toEqual([30, 30]);

  await page.keyboard.press('ArrowRight');
  await expect.poll(sizes).toEqual([31, 31]);
  await page.keyboard.press('Control+z');
  await expect.poll(sizes).toEqual([30, 30]);
  await page.keyboard.press('Control+z');
  await expect.poll(sizes).toEqual([undefined, undefined]);
  await expect(page.locator('.dk-knob output')).toHaveText('Not set');
});

test('a toggle and a choice set what they give, and go without changing the slides', async ({
  page,
}) => {
  await open(page);
  await engine.tool('add_tweak', {
    path,
    label: 'Quiet titles',
    control: { kind: 'toggle' },
    binds: [{ zone: 'title', prop: 'style.color', values: { on: 'muted', off: null } }],
  });
  await engine.tool('add_tweak', {
    path,
    id: 'k-sit',
    label: 'Titles sit',
    control: { kind: 'choice', options: ['left', 'center'] },
    binds: [{ slides: ['s-why'], zone: 'title', prop: 'style.align' }],
  });
  const title = async () => {
    const read = await engine.tool<{ slide: { elements: { zone?: string; style?: object }[] } }>(
      'read_slide',
      { path, slide: 2 },
    );
    return read.slide.elements.find((e) => e.zone === 'title')?.style ?? {};
  };
  await expect(page.locator('.dk-knob')).toHaveCount(2);
  await page.keyboard.press('Alt+k');
  const quiet = page.getByRole('switch', { name: 'Quiet titles' });
  await expect(quiet).toBeFocused();
  await page.keyboard.press('Space');
  await expect(quiet).toBeChecked();
  await expect.poll(title).toMatchObject({ color: 'muted' });
  await expect(page.locator('.dk-knob').nth(1)).toContainText('On slide 2');
  await knob(page, 'Titles sit').selectOption('center');
  await expect.poll(title).toMatchObject({ color: 'muted', align: 'center' });

  await page.getByRole('button', { name: 'Remove Quiet titles' }).click();
  await expect(page.locator('.dk-knob')).toHaveCount(1);
  expect(await title()).toMatchObject({ color: 'muted', align: 'center' });
  // It comes back with undo, though Claude moved another since.
  await engine.tool('set_mode', { path, mode: 'direct' });
  await engine.tool('set_tweak', { path, id: 'k-sit', value: 'left' });
  await expect(knob(page, 'Titles sit')).toHaveValue('left');
  await page.keyboard.press('Control+z');
  await expect(page.locator('.dk-knob')).toHaveCount(2);
});

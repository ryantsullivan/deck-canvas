import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';
import { editSlide } from './files';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start('examples/shapes.deck');
});
test.afterEach(() => engine.stop());

interface El {
  id: string;
  text?: string;
  from?: unknown;
  to?: unknown;
  children?: El[];
  rows?: string[][];
}
const read = async (id: string) => {
  const { slide } = await engine.tool<{ slide: { elements: El[] } }>('read_slide', {
    path: 'sample.deck',
    slide: 2,
  });
  const all = slide.elements.flatMap((e) => [e, ...(e.children ?? [])]);
  return all.find((e) => e.id === id);
};

const open = async (page: Page) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('[data-slide="s-team"]').first().click();
  await expect(page.locator('.dk-stage g[data-id="e-c6"]').first()).toBeVisible();
  const at = async (x: number, y: number) => {
    const s = (await page.locator('.dk-overlay').boundingBox())!;
    return [s.x + (x / 13.333) * s.width, s.y + (y / 7.5) * s.height] as const;
  };
  return at;
};

test('an end of a line is pulled to what it joins, or to a place of its own', async ({ page }) => {
  const at = await open(page);
  await page.mouse.click(...(await at(10, 6.05)));
  const pull = async (side: string, x: number, y: number) => {
    await page.locator(`.dk-end[data-end="${side}"]`).hover();
    await page.mouse.down();
    await page.mouse.move(...(await at(x + 0.2, y + 0.2)));
    await page.mouse.move(...(await at(x, y)));
  };
  // To an element inside a group, which shows while it is over it.
  await pull('to', 10.6, 4.3);
  await expect(page.locator('[data-onto="e-pay"]')).toBeVisible();
  await page.mouse.up();
  await expect.poll(async () => (await read('e-c6'))?.to).toEqual({ element: 'e-pay' });
  expect((await read('e-c6'))?.from).toEqual({ x: 11, y: 6.4 });

  // Pulled a little way along its own line, it still finds the element under the line.
  await pull('to', 10.7, 4.7);
  await expect(page.locator('[data-onto="e-pay"]')).toBeVisible();
  await page.mouse.up();

  // The other end cannot join the same one, so it is put where it is let go.
  await pull('from', 10.6, 4.3);
  await expect(page.locator('[data-onto]')).toHaveCount(0);
  await page.mouse.up();
  await expect.poll(async () => (await read('e-c6'))?.from).toMatchObject({ y: 4.25 });

  // One step takes it back, and the panel does the same without a pointer.
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await read('e-c6'))?.from).toEqual({ x: 11, y: 6.4 });
  const from = page.getByRole('combobox', { name: 'From' });
  await expect(from.locator('option[value="e-pay"]')).toHaveCount(0);
  await from.selectOption('e-lead');
  await expect.poll(async () => (await read('e-c6'))?.from).toEqual({ element: 'e-lead' });
  await from.selectOption('');
  await expect
    .poll(async () => (await read('e-c6'))?.from)
    .toMatchObject({ x: expect.any(Number), y: expect.any(Number) });
});

test('words inside a group are typed without taking it apart', async ({ page }) => {
  const at = await open(page);
  await page.mouse.dblclick(...(await at(6.6, 4.3)));
  const field = page.locator('.dk-typing');
  await expect(field).toHaveText('Assessment');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Review');
  // Tab goes on to the next words in it.
  await page.keyboard.press('Tab');
  await expect(field).toHaveText('Payment');
  await page.keyboard.press('Escape');
  await expect.poll(async () => (await read('e-assess'))?.text).toBe('Review');
  expect((await read('e-teams'))?.children).toHaveLength(3);

  // Enter on the group begins with its first words.
  await expect(page.locator('.dk-selection[data-element="e-teams"]')).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(field).toHaveText('Intake');
});

test('the cells of a table inside a group open on their own', async ({ page }) => {
  editSlide(engine.root, 's-team', (html) =>
    html.replace(
      /<div id="e-assess".*/,
      `<table id="e-assess" data-box="384 0 288 96">
<tr><th>Team</th><th>Size</th></tr>
<tr><td>Claims</td><td>12</td></tr>
</table>`,
    ),
  );
  await open(page);
  // From the keyboard, it comes after the words in the group.
  await page.locator('.dk-stage g[data-id="e-assess"]').first().click({ force: true });
  await page.keyboard.press('Enter');
  await expect(page.locator('.dk-typing')).toHaveText('Intake');
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-typing')).toHaveText('Payment');
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-typing')).toHaveText('Team');
  await page.keyboard.press('Escape');
  await page
    .locator('.dk-stage g[data-id="e-assess"] text', { hasText: /^12$/ })
    .dblclick({ force: true });
  await expect(page.locator('.dk-typing')).toHaveText('12');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('14');
  await page.keyboard.press('Escape');
  await expect
    .poll(async () => (await read('e-assess'))?.rows)
    .toEqual([
      ['Team', 'Size'],
      ['Claims', '14'],
    ]);
  // Tab adds a row past the last cell, and past an empty one it leaves the table.
  await page
    .locator('.dk-stage g[data-id="e-assess"] text', { hasText: /^14$/ })
    .dblclick({ force: true });
  for (let n = 0; n < 2; n++) {
    await page.keyboard.press('Tab');
    await expect(page.locator('.dk-typing')).toHaveText('');
  }
  await page.keyboard.press('Tab');
  await expect(page.locator('.dk-typing')).toHaveCount(0);
  await page.keyboard.press('Escape');
  expect((await read('e-teams'))?.children).toHaveLength(3);
});

import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Read {
  slide: {
    elements: {
      id: string;
      zone?: string;
      text?: string;
      box?: { x: number; y: number; w: number; h: number };
    }[];
  };
}

const readSlide = (n: number) => engine.tool<Read>('read_slide', { path: 'sample.deck', slide: n });

async function center(page: Page, id: string) {
  const box = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2, box };
}

test('the person selects, moves, resizes, retypes and removes elements on the slide', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  const before = await readSlide(1);
  const title = before.slide.elements.find((e) => e.zone === 'title')!;
  const other = before.slide.elements.find((e) => e.id !== title.id)!;
  await expect(page.locator(`.dk-stage g[data-id="${title.id}"]`).first()).toBeVisible();

  // Select, and Claude sees the selection.
  let c = await center(page, title.id);
  await page.mouse.click(c.x, c.y);
  await expect(page.locator(`.dk-selection[data-element="${title.id}"]`)).toBeVisible();
  await expect
    .poll(async () =>
      (
        await engine.tool<{ elements?: { id: string }[] }>('get_selection', { path: 'sample.deck' })
      ).elements?.map((e) => e.id),
    )
    .toEqual([title.id]);

  // Shift adds a second element.
  const o = await center(page, other.id);
  await page.keyboard.down('Shift');
  await page.mouse.click(o.x, o.y);
  await page.keyboard.up('Shift');
  await expect(page.locator('.dk-selection')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-selection')).toHaveCount(0);

  // Drag the title down by about an inch: it takes a box where it was dropped, on the grid.
  c = await center(page, title.id);
  const stage = (await page.locator('.dk-overlay').boundingBox())!;
  const inch = stage.width / 13.333;
  await page.mouse.move(c.x, c.y);
  await page.mouse.down();
  await page.mouse.move(c.x + 10, c.y + 10);
  await page.mouse.move(c.x, c.y + inch);
  await page.mouse.up();
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)?.box)
    .toBeTruthy();
  const box = (await readSlide(1)).slide.elements.find((e) => e.id === title.id)!.box!;
  expect(box.y * 8).toBeCloseTo(Math.round(box.y * 8), 5);

  // Resize from the bottom-right corner.
  const handle = page.locator(`.dk-selection[data-element="${title.id}"] .dk-handle-se`);
  const h = (await handle.boundingBox())!;
  await page.mouse.move(h.x + 5, h.y + 5);
  await page.mouse.down();
  await page.mouse.move(h.x + 5 - inch, h.y + 5 + 10);
  await page.mouse.move(h.x + 5 - inch, h.y + 5 + inch / 2);
  await page.mouse.up();
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)!.box!.w)
    .toBeLessThan(box.w);

  // Quick arrow presses add up: four eighths make half an inch.
  const x0 = (await readSlide(1)).slide.elements.find((e) => e.id === title.id)!.box!.x;
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)!.box!.x)
    .toBeCloseTo(x0 + 0.5, 5);

  // Retype in place.
  c = await center(page, title.id);
  await page.mouse.dblclick(c.x, c.y);
  const field = page.getByRole('textbox', { name: 'Text' });
  await field.fill('Claims move faster');
  await field.press('Enter');
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)?.text)
    .toBe('Claims move faster');
  await expect(page.locator('.dk-stage svg')).toContainText('Claims move faster');

  // Escape is done with it too, and undo takes the words back.
  c = await center(page, title.id);
  await page.mouse.dblclick(c.x, c.y);
  await field.fill('Not this');
  await field.press('Escape');
  await expect(field).toHaveCount(0);
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)?.text)
    .toBe('Not this');
  await expect(page.locator(`.dk-selection[data-element="${title.id}"]`)).toBeVisible();
  await page.keyboard.press('Control+z');
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.find((e) => e.id === title.id)?.text)
    .toBe('Claims move faster');

  // Remove it.
  c = await center(page, title.id);
  await page.mouse.click(c.x, c.y);
  await page.keyboard.press('Delete');
  await expect
    .poll(async () => (await readSlide(1)).slide.elements.some((e) => e.id === title.id))
    .toBe(false);
});

test('several things are resized together, by the box around them and by its numbers', async ({
  page,
}) => {
  const at = { path: 'sample.deck', slide: 7 };
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  const shape = (id: string, x: number, y: number) => ({
    id,
    type: 'shape',
    shape: 'rect',
    box: { x, y, w: 2, h: 1 },
  });
  await engine.tool('edit_slide', { ...at, set: [shape('e-a', 1, 5), shape('e-b', 5, 6)] });
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(6).click();
  await expect(page.locator('.dk-stage g[data-id="e-b"]').first()).toBeVisible();
  const a = await center(page, 'e-a');
  const b = await center(page, 'e-b');
  await page.mouse.click(a.x, a.y);
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-a');
  await page.keyboard.down('Shift');
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up('Shift');
  const inch = a.box.width / 2;
  const pulled = page.locator('.dk-several .dk-handle-nw');
  const from = (await pulled.boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await page.keyboard.down('Control');
  // The box around both, 6 by 2 in, to half its width and height.
  await page.mouse.move(from.x + 5 + 3 * inch, from.y + 5 + inch, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up('Control');
  const boxes = async () => {
    const { elements } = (await readSlide(7)).slide;
    return ['e-a', 'e-b'].map((id) => elements.find((e) => e.id === id)!.box!);
  };
  await expect.poll(async () => (await boxes())[0]!.w).toBeCloseTo(1, 1);
  const [one, two] = await boxes();
  expect(one!.x).toBeCloseTo(4, 1);
  expect(one!.h).toBeCloseTo(0.5, 1);
  expect(two!.x).toBeCloseTo(6, 1);
  expect(two!.x + two!.w).toBeCloseTo(7, 1);
  expect(two!.y + two!.h).toBeCloseTo(7, 1);

  const wide = page.getByLabel('Width, in inches');
  await wide.fill('6');
  await wide.press('Enter');
  await expect.poll(async () => (await boxes())[1]!.w).toBeCloseTo(2, 1);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await boxes()).map((b) => Math.round(b.w * 10))).toEqual([10, 10]);
});

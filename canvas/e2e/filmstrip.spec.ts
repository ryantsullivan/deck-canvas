import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Outline {
  slides: { id: string; title: string | null; skipped?: boolean }[];
}
const read = () => engine.tool<Outline>('read_deck', { path: 'sample.deck' });
const ids = async () => (await read()).slides.map((s) => s.id);

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

test('the person adds, moves, copies, skips and removes slides in the filmstrip', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 1600 });
  await page.goto(link);
  const strip = page.locator('.dk-filmstrip');
  const thumb = (n: number) => strip.locator('.dk-thumb').nth(n - 1);
  await expect(strip.locator('.dk-thumb')).toHaveCount(7);
  const start = await ids();

  // Drag the second slide below the fourth.
  const to = (await thumb(4).boundingBox())!;
  await thumb(2).dragTo(thumb(4), { targetPosition: { x: to.width / 2, y: to.height - 6 } });
  const moved = [start[0], start[2], start[3], start[1], ...start.slice(4)];
  await expect.poll(ids).toEqual(moved);

  // Its menu moves it back up, one place.
  await thumb(4).hover();
  await page.getByRole('button', { name: 'Actions for slide 4' }).click();
  await page.getByRole('menuitem', { name: 'Move up' }).click();
  await expect.poll(ids).toEqual([start[0], start[2], start[1], start[3], ...start.slice(4)]);
  // It is the open slide now, so the key moves it again.
  await expect(thumb(3)).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(ids).toEqual(start);

  // A copy lands after it and opens, with its own id.
  await page.keyboard.press('Alt+Shift+D');
  await expect(strip.locator('.dk-thumb')).toHaveCount(8);
  await expect(thumb(3)).toHaveAttribute('aria-current', 'true');
  await expect.poll(async () => (await ids()).length).toBe(8);
  const deck = await read();
  expect(deck.slides[2]!.title).toBe(deck.slides[1]!.title);
  expect(new Set(deck.slides.map((s) => s.id)).size).toBe(8);

  // Skipping keeps it in the strip, and Claude sees that it is skipped.
  await page.keyboard.press('Alt+H');
  await expect(thumb(3)).toHaveAccessibleName(/^Slide 3, skipped: /);
  await expect.poll(async () => (await read()).slides[2]!.skipped).toBe(true);

  // Deleting it opens the slide that takes its place.
  await page.keyboard.press('Alt+Backspace');
  await expect.poll(ids).toEqual(start);
  await expect(thumb(3)).toHaveAttribute('aria-current', 'true');

  // A new slide goes after the open one and has a title to write; writing it makes it text.
  await page.getByRole('button', { name: 'New slide', exact: true }).click();
  await expect(strip.locator('.dk-thumb')).toHaveCount(8);
  await expect(thumb(4)).toHaveAttribute('aria-current', 'true');
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  const field = page.getByRole('textbox', { name: 'Text' });
  await field.fill('What we need from you');
  await field.press('Enter');
  await expect.poll(async () => (await read()).slides[3]?.title).toBe('What we need from you');
});

test('a right-click on a slide opens it, with what can be done to it', async ({ page }) => {
  await open(page);
  const thumbs = page.locator('.dk-thumb');
  await thumbs.nth(3).click({ button: 'right' });
  await expect(thumbs.nth(3)).toHaveAttribute('aria-current', 'true');
  const menu = page.getByRole('menu', { name: 'Slide 4' });
  await menu.getByRole('menuitem', { name: 'Skip slide' }).click();
  await expect(page.locator('.dk-filmstrip li').nth(3)).toHaveAttribute('data-skipped', 'true');
  await expect(thumbs.nth(3)).toBeFocused();
  // Closed with Escape, the keys are back on the slide it was about.
  await thumbs.nth(1).click({ button: 'right' });
  await page.keyboard.press('Escape');
  await expect(thumbs.nth(1)).toBeFocused();
});

test('shapes are a grid the arrows go through', async ({ page }) => {
  await open(page);
  await page.getByRole('button', { name: 'Insert' }).click();
  const item = (name: string) => page.getByRole('menuitem', { name, exact: true });
  // Typing a name finds its shape.
  await page.keyboard.press('e');
  await expect(item('Ellipse')).toBeFocused();
  await item('Rectangle').focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(item('Ellipse')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(item('Arrow tag')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('menuitem', { name: 'Text' })).toBeFocused();
  await item('Chevron').click();
  await expect(page.locator('.dk-selection')).toHaveCount(1);
});

test('several slides are picked, and moved, copied, skipped and deleted in one step each', async ({
  page,
}) => {
  await open(page);
  const start = await ids();
  const skips = async () => (await read()).slides.flatMap((s, i) => (s.skipped ? [i] : []));
  const before = await skips();
  const thumbs = page.locator('.dk-thumb');
  const picked = page.locator('.dk-thumb[data-picked]');
  const undo = page.getByRole('button', { name: 'Undo', exact: true });

  // Shift picks up to a slide, from the open one, and Control one more or one less.
  await thumbs.nth(1).click();
  await thumbs.nth(3).click({ modifiers: ['Shift'] });
  await expect(picked).toHaveCount(3);
  await expect(thumbs.nth(3)).toHaveAttribute('aria-current', 'true');
  await expect(thumbs.nth(1)).toHaveAccessibleName(/^Slide 2, selected/);
  await thumbs.nth(2).click({ modifiers: ['Control'] });
  await expect(picked).toHaveCount(2);

  // They move together, in their order, and one undo takes them back.
  await page.keyboard.press('Alt+ArrowUp');
  const up = [start[1], start[3], start[0], start[2], ...start.slice(4)];
  await expect.poll(ids).toEqual(up);
  await undo.click();
  await expect.poll(ids).toEqual(start);
  await expect(undo).toBeDisabled();

  // Dragging one of them takes the others along.
  const to = (await thumbs.nth(4).boundingBox())!;
  await thumbs
    .nth(1)
    .dragTo(thumbs.nth(4), { targetPosition: { x: to.width / 2, y: to.height - 6 } });
  const dragged = [start[0], start[2], start[4], start[1], start[3], ...start.slice(5)];
  await expect.poll(ids).toEqual(dragged);
  await undo.click();
  await expect.poll(ids).toEqual(start);

  // The menu of one of them is about all of them.
  await thumbs.nth(1).click({ button: 'right' });
  const menu = page.getByRole('menu', { name: '2 slides' });
  await menu.getByRole('menuitem', { name: 'Skip slide' }).click();
  await expect.poll(skips).toEqual([1, 3]);
  await expect(menu).toBeHidden();
  await undo.click();
  await expect.poll(skips).toEqual(before);

  // Copies go after the last of them, and are what is picked then. Delete takes them away again.
  await thumbs.nth(1).focus();
  await page.keyboard.press('Control+c');
  await page.keyboard.press('Control+v');
  await expect(thumbs).toHaveCount(start.length + 2);
  await expect(picked).toHaveCount(2);
  const copied = (await read()).slides.map((s) => s.title);
  expect([copied[4], copied[5]]).toEqual([copied[1], copied[3]]);
  await thumbs.nth(4).focus();
  await page.keyboard.press('Delete');
  await expect.poll(ids).toEqual(start);
  await undo.click();
  await expect(thumbs).toHaveCount(start.length + 2);
  await undo.click();
  await expect.poll(ids).toEqual(start);

  // Shift with the arrows picks too. A press on the slide leaves only the open one.
  await thumbs.nth(0).click();
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('Shift+ArrowDown');
  await expect(picked).toHaveCount(3);
  await page.keyboard.press('Shift+ArrowUp');
  await expect(picked).toHaveCount(2);
  // So does going on to another slide by key.
  await page.keyboard.press('PageDown');
  await expect(picked).toHaveCount(0);
  await thumbs.nth(1).click({ modifiers: ['Shift'] });
  await expect(picked).toHaveCount(2);
  await page.locator('.dk-overlay').click({ position: { x: 5, y: 5 } });
  await expect(picked).toHaveCount(0);
});

test('the keys go along to the slide that is open after a paste, a delete and an undo', async ({
  page,
}) => {
  await open(page);
  const thumbs = page.locator('.dk-thumb');
  const now = page.locator('.dk-thumb[aria-current="true"]');
  const start = await ids();
  const last = start.length;

  // A copy is open, and Delete takes that one away, not the slide it was pasted after.
  await thumbs.nth(1).click();
  await page.keyboard.press('Control+c');
  await thumbs.nth(last - 2).click();
  await page.keyboard.press('Control+v');
  await expect(thumbs).toHaveCount(last + 1);
  await expect(thumbs.nth(last - 1)).toHaveAttribute('aria-current', 'true');
  await expect(now).toBeFocused();
  await page.keyboard.press('Delete');
  await expect.poll(ids).toEqual(start);
  await expect(now).toBeFocused();
  await page.keyboard.press('Alt+Shift+d');
  await expect(thumbs).toHaveCount(last + 1);
  await expect(now).toBeFocused();
  await page.keyboard.press('Control+z');
  await expect(thumbs).toHaveCount(last);
  await expect(now).toBeFocused();

  // One Delete after another, and from the menu.
  await thumbs.nth(1).click();
  await page.keyboard.press('Delete');
  await expect(thumbs).toHaveCount(last - 1);
  await expect(now).toBeFocused();
  await page.keyboard.press('Delete');
  await expect.poll(ids).toEqual([start[0], ...start.slice(3)]);
  await expect(now).toBeFocused();
  await now.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  await expect(thumbs).toHaveCount(last - 3);
  await expect(now).toBeFocused();

  // Someone who has gone elsewhere is left there, and a new slide has its title typed.
  await page.getByRole('button', { name: 'Present', exact: true }).focus();
  await page.keyboard.press('Alt+Backspace');
  await expect(thumbs).toHaveCount(last - 4);
  await expect(page.getByRole('button', { name: 'Present', exact: true })).toBeFocused();
  await now.focus();
  await page.keyboard.press('Alt+n');
  await expect(thumbs).toHaveCount(last - 3);
  await page.keyboard.type('Costs');
  await expect(page.getByRole('textbox', { name: 'Text' })).toHaveText('Costs');
  await page.keyboard.press('Escape');

  // With none left, New slide has them.
  await now.focus();
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+End');
  await page.keyboard.press('Delete');
  await expect(thumbs).toHaveCount(0);
  await expect(page.locator('.dk-new-slide button').first()).toBeFocused();
});

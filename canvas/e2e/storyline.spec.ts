import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Outline {
  thought?: string;
  slides: { id: string; title: string | null }[];
}
const read = () => engine.tool<Outline>('read_deck', { path: 'sample.deck' });
const titles = async () => (await read()).slides.map((s) => s.title);

test('the storyline is one key away, and titles are retyped, added, moved and cut in it', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dk-stage svg').first()).toBeVisible();
  const start = await titles();
  const title = (n: number) => page.getByRole('textbox', { name: `Title of slide ${n}` });

  await page.keyboard.press('Alt+S');
  await expect(title(1)).toBeFocused();
  // Marks for semibold words never show, and the words keep their look when others change.
  expect(start[1]).toContain('**');
  await expect(title(2)).toHaveValue(start[1]!.replaceAll('**', ''));
  await title(2).click();
  // Going to another window and back leaves the caret where it was.
  await title(2).evaluate((field: HTMLTextAreaElement) => {
    field.setSelectionRange(6, 6);
    field.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  });
  await page.waitForTimeout(100);
  expect(await title(2).evaluate((f: HTMLTextAreaElement) => f.selectionStart)).toBe(6);
  await title(1).click();
  await expect(title(2)).toHaveValue(start[1]!.replaceAll('**', ''));
  expect(await titles()).toEqual(start);
  await title(2).fill(`Today ${(await title(2).inputValue()).replace(/^C/, 'c')}`);
  await title(1).click();
  await expect.poll(async () => (await titles())[1]).toBe(`Today ${start[1]!.replace(/^C/, 'c')}`);
  const thought = page.getByRole('textbox', { name: 'Governing thought' });
  await thought.fill('Claims can be paid in two days instead of nine');
  await thought.press('Enter');
  await expect
    .poll(async () => (await read()).thought)
    .toBe('Claims can be paid in two days instead of nine');

  // Enter saves a title and starts the next slide, ready to type.
  await title(2).fill('Every claim waits on three hand-offs');
  await title(2).press('Enter');
  await expect(title(3)).toBeFocused();
  await expect(title(3)).toHaveValue('');
  await page.keyboard.type('Two of them add nothing');
  await page.keyboard.press('Tab');
  await expect
    .poll(async () => (await titles()).slice(0, 4))
    .toEqual([
      start[0],
      'Every claim waits on three hand-offs',
      'Two of them add nothing',
      start[2],
    ]);

  // The key moves a slide while its title has focus, and its number drags it back.
  await title(3).focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(async () => (await titles())[1]).toBe('Two of them add nothing');
  await expect(title(2)).toBeFocused();
  const rows = page.locator('.dk-storyline li');
  const row = (await rows.nth(2).boundingBox())!;
  await rows
    .nth(1)
    .locator('.dk-story-n')
    .dragTo(rows.nth(2), { targetPosition: { x: row.width / 2, y: row.height - 4 } });
  await expect.poll(async () => (await titles())[2]).toBe('Two of them add nothing');

  // A slide added from the menu is ready to type in too.
  await rows.nth(2).getByRole('button', { name: 'Actions for slide 3' }).click();
  await page.getByRole('menuitem', { name: 'New slide after' }).click();
  await expect(title(4)).toBeFocused();
  await expect(title(4)).toHaveValue('');
  await rows.nth(3).getByRole('button', { name: 'Actions for slide 4' }).click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  // It goes once its menu has closed, and takes the focus with it, so not under the next menu.
  await expect.poll(async () => (await titles()).length).toBe(start.length + 1);

  await rows.nth(2).getByRole('button', { name: 'Actions for slide 3' }).click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  await expect.poll(async () => (await titles()).length).toBe(start.length);

  // Claude's storyline shows up here, and words typed when the person leaves by the key are kept.
  const deck = await read();
  await engine.tool('set_storyline', {
    path: 'sample.deck',
    thought: 'Pay claims in two days',
    slides: deck.slides.map((s) => ({ id: s.id, title: s.title ?? 'Untitled' })),
  });
  await expect(thought).toHaveValue('Pay claims in two days');
  await title(1).fill('Pay claims in two days');
  await page.getByRole('button', { name: 'Storyline' }).click();
  await expect(page.locator('.dk-editor')).toBeVisible();
  await expect.poll(async () => (await titles())[0]).toBe('Pay claims in two days');

  // Words being typed on the slide are kept as well.
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  await page.getByRole('textbox', { name: 'Text' }).fill('Two days, not nine');
  await page.getByRole('button', { name: 'Storyline' }).click();
  await expect(title(1)).toHaveValue('Two days, not nine');
  // Escape leaves it, and the slide has the keys.
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-editor')).toBeVisible();
  await expect(page.locator('.dk-catch')).toBeFocused();
});

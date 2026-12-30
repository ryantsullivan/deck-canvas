import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Read {
  slide: { id: string; elements: { id: string; zone?: string; text?: string }[] };
}
const deck = { path: 'sample.deck' };
const read = (slide: string | number) => engine.tool<Read>('read_slide', { ...deck, slide });
const textOf = async (slide: string, id: string) =>
  (await read(slide)).slide.elements.find((e) => e.id === id)?.text;
const openCount = async () =>
  (await engine.tool<{ suggestions: unknown[] }>('list_suggestions', deck)).suggestions.length;

test('the person sees a suggested change before and after, and takes or leaves it', async ({
  page,
}) => {
  const opened = await engine.tool<{ link: string; slides: { id: string }[] }>('open_deck', deck);
  await engine.tool('set_mode', { ...deck, mode: 'suggest' });
  const { slide } = await read(1);
  const [one, two] = slide.elements.filter((e) => typeof e.text === 'string');
  const edit = (id: string, element: string, text: string, reason: string) =>
    engine.tool('edit_slide', {
      ...deck,
      slide: id,
      reason,
      set: [{ ...slide.elements.find((e) => e.id === element), text }],
    });
  await edit(slide.id, one!.id, 'A plainer title', 'Say it in fewer words');
  await edit(slide.id, two!.id, 'A plainer line', 'Match the title');

  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(opened.link);
  const rail = page.getByRole('complementary', { name: 'Comments and suggestions' });
  const card = (id: string) => rail.locator(`[data-change="element:${id}"]`);

  // Before and after, each change with its reason; the deck is as it was.
  await expect(page.locator('.dk-stage > .dk-suggested svg')).toContainText('A plainer title');
  await expect(page.locator('.dk-editor svg').first()).not.toContainText('A plainer title');
  await expect(page.locator('.dk-suggested .dk-mark')).toHaveCount(2);
  await expect(card(one!.id)).toContainText('Say it in fewer words');
  await expect(card(one!.id).locator('del')).toContainText(one!.text!.slice(0, 10));
  await expect(card(one!.id)).not.toContainText('**');
  await expect(card(one!.id).locator('ins')).toContainText('A plainer title');
  await expect(page.getByRole('toolbar', { name: 'Review suggestions' })).toContainText(
    '2 suggestions',
  );

  // Comparing, the slide stays as large as it is while something is picked.
  await page.setViewportSize({ width: 1440, height: 900 });
  const shown = page.locator('.dk-editor');
  const before = await shown.boundingBox();
  await page.locator(`.dk-editor g[data-id="${two!.id}"]`).first().click({ force: true });
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await expect(page.locator('.dc-bubble-button').first()).toBeVisible();
  expect(await shown.boundingBox()).toEqual(before);
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  expect(await shown.boundingBox()).toEqual(before);

  // One change taken, the other left.
  await card(one!.id)
    .getByRole('button', { name: /^Accept/ })
    .click();
  await expect(card(one!.id)).toHaveCount(0);
  await expect(page.locator('.dk-editor svg').first()).toContainText('A plainer title');
  await expect.poll(() => textOf(slide.id, one!.id)).toBe('A plainer title');
  // The keys go on to the next one, and after the last back to the slide.
  await expect(card(two!.id).getByRole('button', { name: /^Accept/ })).toBeFocused();
  await expect(page.locator('.dk-suggested .dk-mark')).toHaveCount(1);
  await card(two!.id)
    .getByRole('button', { name: /^Reject/ })
    .click();
  await expect(card(two!.id)).toHaveCount(0);
  await expect.poll(openCount).toBe(0);
  expect(await textOf(slide.id, two!.id)).toBe(two!.text);
  await expect(page.locator('.dk-catch')).toBeFocused();

  // Suggestions that come while the person is on the slide leave it where it is, and as large.
  const editor = page.locator('.dk-editor');
  const at = (await page.locator(`.dk-editor g[data-id="${one!.id}"]`).first().boundingBox())!;
  await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  const size = await editor.boundingBox();
  await edit(slide.id, one!.id, 'Title two', 'Try another');
  await edit(slide.id, two!.id, 'Line two', 'Try another');
  await expect(rail.getByRole('button', { name: 'Accept these' })).toBeVisible();
  await expect(page.locator('.dk-suggested')).toHaveCount(0);
  expect(await editor.boundingBox()).toEqual(size);
  const compare = page.getByRole('button', { name: 'Compare' });
  await expect(compare).toHaveAttribute('aria-pressed', 'false');
  await compare.click();
  await expect(page.locator('.dk-suggested svg')).toContainText('Title two');
  await page.keyboard.press('Alt+w');
  await expect(page.locator('.dk-suggested')).toHaveCount(0);
  // Escape leaves it too.
  await page.keyboard.press('Alt+w');
  await expect(page.locator('.dk-suggested svg')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-suggested')).toHaveCount(0);
  await rail.getByRole('button', { name: 'Accept these' }).click();
  await expect.poll(() => textOf(slide.id, two!.id)).toBe('Line two');

  // A change to a part the person edited since cannot go in over it.
  await edit(slide.id, one!.id, 'Title three', 'Third time');
  await edit(slide.id, two!.id, 'Line three', 'Match it');
  const box = (await page.locator(`.dk-editor g[data-id="${one!.id}"]`).first().boundingBox())!;
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
  const field = page.getByRole('textbox', { name: 'Text', exact: true });
  await field.fill('My own title');
  await field.press('Enter');
  await expect(card(one!.id)).toContainText('This part changed since');
  await expect(card(one!.id).getByRole('button', { name: /^Accept/ })).toHaveCount(0);

  // The keys go to the reject of a card that has only that.
  await card(two!.id)
    .getByRole('button', { name: /^Accept/ })
    .click();
  await expect(card(two!.id)).toHaveCount(0);
  await expect(card(one!.id).getByRole('button', { name: /^Reject/ })).toBeFocused();

  // The whole deck: a new slide, shown where it would go, and a new order.
  const ids = opened.slides.map((s) => s.id);
  await engine.tool('build_slide', {
    ...deck,
    reason: 'Close with the ask',
    layout: 'exhibit',
    elements: [{ id: 'e-t', zone: 'title', type: 'text', text: 'Approve the pilot' }],
  });
  await engine.tool('reorder_slides', {
    ...deck,
    reason: 'Lead with the numbers',
    order: [ids[0], ids[2], ids[1], ...ids.slice(3)],
  });
  await expect(rail.getByText('Lead with the numbers')).toBeVisible();
  await page.getByRole('button', { name: 'Suggested slide' }).click();
  await expect(page.locator('.dk-suggested svg')).toContainText('Approve the pilot');
  await expect(rail.getByText('Close with the ask')).toBeVisible();
  // Claude knows the person is on the slide it suggested, not the one before.
  await expect
    .poll(async () => engine.tool('get_selection', deck))
    .toMatchObject({ n: null, elements: [] });
  await page.getByRole('button', { name: 'Accept all' }).click();
  await expect(page.locator('.dk-thumb')).toHaveCount(ids.length + 1);
  await expect(page.locator('.dk-thumb[data-suggested]')).toHaveCount(0);
  await expect.poll(async () => (await read(2)).slide.id).toBe(ids[2]);
  await page.getByRole('button', { name: 'Slide 1, with suggestions' }).click();
  // The one that could not go in is still open, to reject.
  await expect(page.getByRole('toolbar', { name: 'Review suggestions' })).toContainText(
    '1 suggestion',
  );
  await expect(page.getByRole('button', { name: 'Accept all' })).toBeDisabled();
  await page.getByRole('button', { name: 'Reject all' }).click();
  await expect.poll(openCount).toBe(0);
  expect(await textOf(slide.id, one!.id)).toBe('My own title');
});

test('the keys that settle a suggestion do so while words are typed, and keep the words', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', deck);
  await engine.tool('set_mode', { ...deck, mode: 'suggest' });
  const { slide } = await read(1);
  const [one, two] = slide.elements.filter((e) => typeof e.text === 'string');
  const suggest = (text: string) =>
    engine.tool('edit_slide', {
      ...deck,
      slide: slide.id,
      reason: 'Say it in fewer words',
      set: [{ ...two!, text }],
    });
  await suggest('A line to take');
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.goto(link);
  const review = page.getByRole('button', { name: /^Review 1/ });
  await expect(review).toBeVisible();
  const field = page.getByRole('textbox', { name: 'Text', exact: true });
  const type = async (words: string) => {
    await page.locator(`.dk-editor g[data-id="${one!.id}"]`).first().dblclick({ force: true });
    await expect(field).toBeFocused();
    await page.keyboard.press('Control+a');
    await page.keyboard.type(words);
  };

  // With none gone to, the key does nothing, and the typing goes on.
  await type('Words of');
  await page.keyboard.press('Control+Alt+Enter');
  await expect(field).toBeFocused();
  await page.keyboard.type(' mine');
  await expect(field).toHaveText('Words of mine');
  await page.keyboard.press('Escape');
  expect(await openCount()).toBe(1);

  await page.keyboard.press('Control+Alt+.');
  await type('Typed words');
  await page.keyboard.press('Control+Alt+Enter');
  await expect.poll(openCount).toBe(0);
  await expect.poll(() => textOf(slide.id, two!.id)).toBe('A line to take');
  await expect.poll(() => textOf(slide.id, one!.id)).toBe('Typed words');
  await expect(field).toHaveCount(0);

  await suggest('A line to leave');
  await expect(review).toBeVisible();
  await page.keyboard.press('Control+Alt+.');
  await type('More words');
  await page.keyboard.press('Control+Alt+Backspace');
  await expect.poll(openCount).toBe(0);
  await expect.poll(() => textOf(slide.id, one!.id)).toBe('More words');
  expect(await textOf(slide.id, two!.id)).toBe('A line to take');

  // Words typed over the very part that would change stay, and so does the suggestion.
  await engine.tool('edit_slide', {
    ...deck,
    slide: slide.id,
    reason: 'Try another title',
    set: [{ ...one!, text: 'Not mine' }],
  });
  await expect(review).toBeVisible();
  await page.keyboard.press('Control+Alt+.');
  await type('Still mine');
  await page.keyboard.press('Control+Alt+Enter');
  await expect.poll(() => textOf(slide.id, one!.id)).toBe('Still mine');
  await expect(field).toBeFocused();
  expect(await openCount()).toBe(1);
});

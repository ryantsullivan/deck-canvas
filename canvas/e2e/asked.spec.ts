import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

// What the page shows of comments beside the rail: marks on the slide, counts in the filmstrip, and
// whether Claude hears of a question. Then the commands a person tries first.

let engine: Engine;
test.beforeEach(async ({ context }) => {
  engine = await Engine.start();
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
});
test.afterEach(() => engine.stop());

async function open(page: Page, n: number) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await thumb(page, n).click();
  await onSlide(page, n);
}
const thumb = (page: Page, n: number) => page.locator('.dk-thumb').nth(n - 1);
const onSlide = (page: Page, n: number) =>
  expect(page.locator('.dk-catch')).toHaveAttribute('aria-label', new RegExp(`Slide ${n} of`));
const press = (page: Page, id: string) =>
  page.locator(`.dk-stage g[data-id="${id}"]`).first().click({ force: true });
const element = async (slide: number, id: string) => {
  const read = await engine.tool<{
    slide: { elements: { id: string; text?: string; style?: Record<string, unknown> }[] };
  }>('read_slide', { path: 'sample.deck', slide });
  return read.slide.elements.find((e) => e.id === id);
};

test('an open comment marks what it is about, and the mark leads to it', async ({ page }) => {
  await open(page, 3);
  await press(page, 'e-title');
  await page.keyboard.press('Alt+m');
  await page.getByRole('textbox', { name: 'Comment' }).fill('Is this the right year?');
  await page.keyboard.press('Control+Enter');
  const mark = page.getByRole('button', { name: 'Comment: Is this the right year?' });
  await expect(mark).toBeVisible();
  const said = thumb(page, 3).getByText('1 comment');
  await expect(said).toBeAttached();

  await page.keyboard.press('Escape');
  await mark.click();
  await expect(page.getByRole('textbox', { name: 'Reply' })).toBeFocused();
  // Escape goes back to the slide, and what was typed waits.
  await page.keyboard.type('It is 2026');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await mark.click();
  await expect(page.getByRole('textbox', { name: 'Reply' })).toBeFocused();
  await expect(page.getByRole('textbox', { name: 'Reply' })).toHaveValue('It is 2026');
  await page.locator('[data-thread]').getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByRole('textbox', { name: 'Reply' })).toHaveValue('');
  // So does a new comment, until it is canceled.
  await page.keyboard.press('Alt+m');
  await page.keyboard.type('And the source');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  const draft = page.locator('[data-draft]');
  await expect(draft.getByRole('textbox', { name: 'Comment' })).toHaveValue('And the source');
  await draft.getByRole('button', { name: 'Cancel' }).click();
  await expect(draft).toHaveCount(0);
  // The slide opened again does not take the keys to it.
  await thumb(page, 4).click();
  await onSlide(page, 4);
  await thumb(page, 3).click();
  await onSlide(page, 3);
  await expect(thumb(page, 3)).toBeFocused();
  // Resolved, it has nothing more to say.
  await page.locator('[data-thread]').getByRole('button', { name: 'Resolve' }).click();
  await expect(mark).toHaveCount(0);
  // The keys stay with it.
  await expect(page.locator('[data-thread] :focus, [data-thread]:focus')).toHaveCount(1);
  await expect(said).toHaveCount(0);
});

test('a mark for several comments opens the newest, and then the others', async ({ page }) => {
  await open(page, 3);
  for (const words of ['Check the source', 'Is Q3 right?']) {
    await press(page, 'e-chart');
    await expect(page.locator('.dk-selection')).toBeVisible();
    await page.keyboard.press('Alt+m');
    await page.getByRole('textbox', { name: 'Comment' }).fill(words);
    await page.keyboard.press('Control+Enter');
    await expect(page.locator('[data-thread]').filter({ hasText: words })).toBeVisible();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(20);
  }
  const mark = page.getByRole('button', { name: /^2 comments/ });
  const replying = (words: string) =>
    expect(
      page.locator('[data-thread]').filter({ hasText: words }).getByRole('textbox'),
    ).toBeFocused();
  await expect(mark).toHaveAccessibleName('2 comments: Is Q3 right?');
  await mark.click();
  await replying('Is Q3 right?');
  await mark.click();
  await replying('Check the source');
  await mark.click();
  await replying('Is Q3 right?');

  // What is said since comes first again.
  const card = page.locator('[data-thread]').filter({ hasText: 'Check the source' });
  const thread = await card.getAttribute('data-thread');
  await engine.tool('reply', {
    path: 'sample.deck',
    thread,
    body: 'It is the 2026 count.',
  });
  await expect(mark).toHaveAccessibleName('2 comments: Check the source');
  await mark.click();
  await replying('It is the 2026 count.');
});

test('a question says whether Claude is there to hear it', async ({ page }) => {
  let listening = false;
  await page.route('**/api/deck/listening?*', (route) => route.fulfill({ json: { listening } }));
  await open(page, 1);
  await page.keyboard.press('Alt+a');
  await page.getByRole('textbox', { name: 'Question for the AI' }).fill('Is this too long?');
  await page.keyboard.press('Control+Enter');
  const card = page.locator('[data-thread]');
  await expect(card).toContainText(
    'The AI is not listening now. Your question is kept until it is.',
  );
  listening = true;
  await expect(card).toContainText('Waiting for the AI.', { timeout: 10_000 });
});

test('a question just sent is in sight, also the second one below a long panel', async ({
  page,
}) => {
  await open(page, 3);
  await press(page, 'e-chart');
  for (const words of ['Is Q3 right?', 'Which team saved the most?']) {
    await page.keyboard.press('Alt+a');
    await page.getByRole('textbox', { name: 'Question for the AI' }).fill(words);
    await page.keyboard.press('Control+Enter');
    const card = page.locator('[data-thread]').filter({ hasText: words });
    await expect(card.getByText(words)).toBeInViewport({ ratio: 1 });
    await expect(card.getByText(/^The AI is not listening now/)).toBeInViewport({ ratio: 1 });
  }
});

test('the menu of a slide in the list cuts it, and asks about it', async ({ page }) => {
  await open(page, 3);
  const slides = page.locator('.dk-thumb');
  const all = await slides.count();
  const item = (name: string) => page.getByRole('menuitem', { name });
  await thumb(page, 2).click({ button: 'right' });
  await item('Cut slide').click();
  await expect(slides).toHaveCount(all - 1);
  await thumb(page, 1).click({ button: 'right' });
  await item('Paste').click();
  await expect(slides).toHaveCount(all);

  await thumb(page, 4).click({ button: 'right' });
  await item('Ask AI').click();
  await expect(page.getByRole('textbox', { name: 'Question for the AI' })).toBeFocused();
  await onSlide(page, 4);
  await page.keyboard.press('Escape');

  // About the slide, whatever is selected on it.
  await press(page, 'e-title');
  await expect(page.locator('.dk-selection')).toBeVisible();
  await thumb(page, 4).click({ button: 'right' });
  await item('Comment').click();
  await page.getByRole('textbox', { name: 'Comment' }).fill('Do we need this one?');
  await page.keyboard.press('Control+Enter');
  await expect(page.locator('.dk-comment-mark')).toHaveAttribute('data-whole', 'true');
});

test('a slide that undo brings back is the open one, and stays open when the page is loaded again', async ({
  page,
}) => {
  await open(page, 4);
  const slides = page.locator('.dk-thumb');
  const all = await slides.count();
  await page.keyboard.press('Alt+Backspace');
  await expect(slides).toHaveCount(all - 1);
  await thumb(page, 1).click();
  await onSlide(page, 1);
  await page.keyboard.press('Control+z');
  await expect(slides).toHaveCount(all);
  await onSlide(page, 4);
  await page.reload();
  await onSlide(page, 4);
});

test('the words of a box change by key, and the deck is renamed and left by key', async ({
  page,
}) => {
  await open(page, 2);
  const id = 'e-body';
  await press(page, id);
  const words = async () => (await element(2, id))?.text ?? '';
  const style = async () => (await element(2, id))?.style ?? {};
  const before = await words();
  await page.keyboard.press('Control+b');
  await expect.poll(words).toContain('**');
  await page.keyboard.press('Control+z');
  await expect.poll(words).toBe(before);
  await page.keyboard.press('Control+Shift+E');
  await expect.poll(style).toMatchObject({ align: 'center' });
  await page.keyboard.press('Control+Shift+Period');
  await expect.poll(async () => (await style()).size).toBeTruthy();

  // While its words are typed too, where the browser would load the page again.
  await page.keyboard.press('Enter');
  await page.keyboard.type('Soon: ');
  await page.keyboard.press('Control+Shift+R');
  await page.keyboard.type('really');
  await page.keyboard.press('Control+Enter');
  await expect.poll(style).toMatchObject({ align: 'right' });
  await expect.poll(words).toContain('Soon: really');

  await page.keyboard.press('F2');
  await expect(page.getByRole('textbox', { name: 'Deck title' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await page.keyboard.press('Alt+Shift+H');
  await expect(page.getByRole('heading', { name: 'All files' })).toBeVisible();
});

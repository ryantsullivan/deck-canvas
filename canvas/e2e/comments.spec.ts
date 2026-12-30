import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface SavedThread {
  id: string;
  anchor: { slide: string; element?: string; elements?: string[]; quote?: string };
  status?: string;
  comments: { body: string; toClaude?: boolean; author: { kind: string } }[];
}

function saved(): SavedThread[] {
  try {
    const file = join(engine.root, 'sample.deck', 'comments.json');
    return (JSON.parse(readFileSync(file, 'utf8')) as { threads: SavedThread[] }).threads;
  } catch {
    return [];
  }
}

interface Feedback {
  requests: {
    thread: string;
    elements: string[];
    quote: string | null;
    comments: { body: string }[];
  }[];
}

async function click(page: Page, id: string, shift = false) {
  const box = (await page.locator(`.dk-stage g[data-id="${id}"]`).first().boundingBox())!;
  if (shift) await page.keyboard.down('Shift');
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  if (shift) await page.keyboard.up('Shift');
  return box;
}

test('the person comments on an element, asks Claude about several, and resolves and reopens', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(link);
  const read = await engine.tool<{
    slide: { id: string; elements: { id: string; zone?: string; text?: string }[] };
  }>('read_slide', { path: 'sample.deck', slide: 1 });
  const slide = read.slide;
  const title = slide.elements.find((e) => e.zone === 'title')!;
  const other = slide.elements.find((e) => e.id !== title.id)!;
  await expect(page.locator(`.dk-stage g[data-id="${title.id}"]`).first()).toBeVisible();
  const rail = page.getByRole('complementary', { name: 'Comments and suggestions' });
  await expect(rail.getByText('No comments on this slide.')).toBeVisible();

  // A comment on the title.
  await click(page, title.id);
  await rail.getByRole('button', { name: 'Comment', exact: true }).click();
  await rail.getByRole('textbox', { name: 'Comment' }).fill('Could this be shorter?');
  await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
  const card = rail.locator('.dc-thread', { hasText: 'Could this be shorter?' });
  await expect(card).toBeVisible();
  await expect.poll(() => saved().length).toBe(1);
  const first = saved()[0]!;
  expect(first.anchor).toEqual({ slide: slide.id, element: title.id });
  expect(first.comments[0]!.toClaude).toBeUndefined();

  // Ask AI about two elements: the request reaches the session.
  await page.keyboard.press('Escape');
  await click(page, title.id);
  await click(page, other.id, true);
  await rail.getByRole('button', { name: 'Ask AI' }).click();
  await rail.getByRole('textbox', { name: 'Question for the AI' }).fill('Make these agree');
  await rail.getByRole('button', { name: 'Ask AI' }).last().click();
  await expect(rail.getByText('Kept for the AI')).toBeVisible();
  await expect(
    rail.getByText('The AI is not listening now. Your question is kept until it is.'),
  ).toBeVisible();
  // The keys are back on the slide.
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect
    .poll(async () =>
      (await engine.tool<Feedback>('get_feedback', { path: 'sample.deck' })).requests.map(
        (r) => r.elements,
      ),
    )
    .toEqual([[title.id, other.id]]);
  const ask = (await engine.tool<Feedback>('get_feedback', { path: 'sample.deck' })).requests[0]!;

  // The page says so once Claude has it.
  await expect(rail.getByText('The AI has seen this.')).toBeVisible();
  await expect(
    rail.getByText('The AI is not listening now. Your question is kept until it is.'),
  ).toHaveCount(0);

  // Claude answers in the thread; the page shows it.
  await engine.tool('reply', {
    path: 'sample.deck',
    thread: ask.thread,
    body: 'Both now say 12 days.',
  });
  const askCard = rail.locator('.dc-thread', { hasText: 'Make these agree' });
  await expect(askCard.getByText('Both now say 12 days.')).toBeVisible();
  await expect(rail.getByText('The AI has seen this.')).toHaveCount(0);

  // A comment on words picked while retyping.
  await page.keyboard.press('Escape');
  const box = await click(page, title.id);
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
  const field = page.getByRole('textbox', { name: 'Text', exact: true });
  const words = (title.text ?? '').split(/\s+/).slice(0, 2).join(' ');
  await field.evaluate((el, n) => {
    const text = document.createTreeWalker(el, NodeFilter.SHOW_TEXT).nextNode()!;
    getSelection()!.setBaseAndExtent(text, 0, text, n);
  }, words.length);
  // Leaving the text keeps the words picked, for Claude too.
  await field.blur();
  await expect
    .poll(
      async () =>
        (await engine.tool<{ quote?: string }>('get_selection', { path: 'sample.deck' })).quote,
    )
    .toBe(words);
  await rail.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(rail.locator('.dc-thread[aria-label="New comment"] .dc-thread-quote')).toHaveText(
    words,
  );
  await rail.getByRole('textbox', { name: 'Comment' }).fill('Plainer words');
  await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
  await expect
    .poll(() => saved().find((t) => t.comments[0]!.body === 'Plainer words')?.anchor.quote)
    .toBe(words);

  // Those words were for that comment only: the next one on the title is on all of it.
  await click(page, title.id);
  await rail.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(rail.locator('.dc-thread[aria-label="New comment"] .dc-thread-quote')).toHaveText(
    title.text!,
  );
  await rail.getByRole('button', { name: 'Cancel' }).first().click();

  // Reply, resolve and reopen the first thread.
  await card.getByRole('textbox', { name: 'Reply' }).fill('Or move the rest to the notes');
  await card.getByRole('button', { name: 'Reply', exact: true }).click();
  await expect(card.getByText('Or move the rest to the notes')).toBeVisible();
  await card.getByRole('button', { name: 'Resolve' }).click();
  await expect.poll(() => saved().find((t) => t.id === first.id)?.status).toBe('resolved');
  const folded = rail.locator(`.dc-thread[data-thread="${first.id}"]`);
  await expect(folded).toContainText('Resolved');
  await folded.getByRole('button', { name: 'Reopen' }).click();
  await expect.poll(() => saved().find((t) => t.id === first.id)?.status).toBe('open');
  expect(
    saved()
      .find((t) => t.id === first.id)!
      .comments.map((c) => c.body),
  ).toEqual(['Could this be shorter?', 'Or move the rest to the notes']);

  // Picking a thread selects what it is on.
  await click(page, other.id);
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await askCard.locator('.dc-thread-quote').click();
  await expect(page.locator('.dk-selection')).toHaveCount(2);

  // With nothing selected, a comment is on the whole slide.
  const stage = (await page.locator('.dk-stage .dk-slide').first().boundingBox())!;
  await page.mouse.click(stage.x + 4, stage.y + 4);
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await rail.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(rail.locator('.dc-thread[aria-label="New comment"] .dc-thread-quote')).toHaveText(
    'The whole slide',
  );
  await rail.getByRole('textbox', { name: 'Comment' }).fill('Too busy');
  // Words typed so far are kept while the person looks at another slide.
  await page.getByRole('button', { name: /^Slide 2\b/ }).click();
  await expect(rail.getByText('No comments on this slide.')).toBeVisible();
  await page.getByRole('button', { name: /^Slide 1\b/ }).click();
  await expect(rail.getByRole('textbox', { name: 'Comment' })).toHaveValue('Too busy');
  await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
  await expect
    .poll(() => saved().find((t) => t.comments[0]!.body === 'Too busy')?.anchor)
    .toEqual({ slide: slide.id });
});

test('one press on the tick resolves a thread just after a reply', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  // The panel of a chart is longer than this window, so it is scrolled to its end.
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(2).click();
  await click(page, 'e-chart');
  await page.keyboard.press('Alt+m');
  const rail = page.getByRole('complementary', { name: 'Comments and suggestions' });
  await rail.getByRole('textbox', { name: 'Comment' }).fill('Which year is this?');
  await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
  const card = rail.locator('.dc-thread', { hasText: 'Which year is this?' });
  await card.getByRole('textbox', { name: 'Reply' }).fill('The last one');
  // With the keys, so the field stays open for the next one.
  await page.keyboard.press('Control+Enter');
  await expect(card.getByText('The last one')).toBeVisible();
  await rail.evaluate((e) => {
    e.scrollTop = e.scrollHeight;
  });
  const tick = (await card.getByRole('button', { name: 'Resolve' }).boundingBox())!;
  await page.mouse.move(tick.x + tick.width / 2, tick.y + tick.height / 2);
  await page.mouse.down();
  // As long as a hand takes to let go.
  await page.waitForTimeout(120);
  await page.mouse.up();
  await expect
    .poll(() => saved().find((t) => t.comments[0]!.body === 'Which year is this?')?.status)
    .toBe('resolved');
});

test('the mark of a comment has the menu of the comment, clear of the toolbar', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(3).click();
  await click(page, 'e-title');
  await page.keyboard.press('Alt+m');
  await page.keyboard.type('Is this the latest?');
  await page.keyboard.press('Control+Enter');
  const mark = page.locator('.dk-comment-mark', { hasNotText: /[2-9]/ });
  await expect(mark).toBeVisible();
  await click(page, 'e-title');
  const [bar, at] = [await page.locator('.dk-bar').boundingBox(), await mark.boundingBox()];
  const apart =
    bar!.x + bar!.width <= at!.x ||
    at!.x + at!.width <= bar!.x ||
    bar!.y + bar!.height <= at!.y ||
    at!.y + at!.height <= bar!.y;
  expect(apart).toBe(true);
  await mark.click({ button: 'right' });
  const menu = page.getByRole('menu', { name: 'This comment' });
  await expect(menu.getByRole('menuitem')).toHaveText([/Reply/, /Copy text/, /Resolve/]);
  await expect(page.getByRole('menu')).toHaveCount(1);
  await menu.getByRole('menuitem', { name: 'Resolve' }).click();
  await expect
    .poll(() => saved().find((t) => t.comments[0]!.body === 'Is this the latest?')?.status)
    .toBe('resolved');
  await expect(mark).toHaveCount(0);
});

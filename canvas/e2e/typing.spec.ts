import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';
import { retyped } from '../src/rich';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const text = async (n: number, id: string) =>
  (
    await engine.tool<{ slide: { elements: { id: string; text?: string }[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements.find((e) => e.id === id)?.text;

const words = (page: Page) => page.getByRole('textbox', { name: 'Text' });

async function open(page: Page, n: number, id: string) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  const drawn = page.locator(`.dk-stage g[data-id="${id}"]`).first();
  await expect(drawn).toBeVisible();
  return drawn;
}

/** Where each line's own words are on the page: their left edge and their middle. */
const at = (rects: DOMRect[]) => rects.map((r) => ({ x: r.left, y: (r.top + r.bottom) / 2 }));

for (const [n, id, what] of [
  [1, 'e-title', 'a title'],
  [2, 'e-body', 'bullets'],
  [5, 'e-b', 'the words of a shape'],
] as const)
  test(`${what} stay where they are when typing begins`, async ({ page }) => {
    const drawn = await open(page, n, id);
    const before = await drawn
      .locator('text')
      .evaluateAll((all) =>
        all.filter((t) => t.textContent !== '•').map((t) => t.getBoundingClientRect().toJSON()),
      );
    await drawn.dblclick({ force: true });
    await expect(words(page)).toBeFocused();
    await expect(drawn.locator('text').first()).toBeHidden();
    const after = await words(page).evaluate((field) => {
      // One rectangle for each line as it wraps.
      const lines: DOMRect[] = [];
      for (const p of field.children) {
        const range = document.createRange();
        range.selectNodeContents(p);
        for (const r of range.getClientRects()) {
          const last = lines.at(-1);
          if (last && Math.abs(last.bottom - r.bottom) < 3)
            last.width = Math.max(last.right, r.right) - last.left;
          else lines.push(DOMRect.fromRect(r));
        }
      }
      return lines.map((r) => r.toJSON());
    });
    expect(after).toHaveLength(before.length);
    at(before as DOMRect[]).forEach((b, i) => {
      const a = at(after as DOMRect[])[i]!;
      expect(Math.abs(a.x - b.x)).toBeLessThan(2.5);
      expect(Math.abs(a.y - b.y)).toBeLessThan(2.5);
    });
    // Leaving the words as they were changes nothing, however they are marked.
    const was = await text(n, id);
    await page.keyboard.press('Escape');
    await expect(drawn.locator('text').first()).toBeVisible();
    await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', id);
    await page.waitForTimeout(200);
    expect(await text(n, id)).toBe(was);
  });

test('bold and bullets are typed as they look', async ({ page }) => {
  const drawn = await open(page, 2, 'e-body');
  await drawn.dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Plain ');
  await page.keyboard.press('Control+b');
  await page.keyboard.type('strong');
  await page.keyboard.press('Control+b');
  await page.keyboard.press('Enter');
  // The first line was a bullet, so this one is too. An empty bullet and Enter step out of it.
  await page.keyboard.press('Enter');
  await page.keyboard.type('- one');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Tab');
  await page.keyboard.type('two');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.type('three');
  await expect(words(page)).not.toContainText('*');
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => text(2, 'e-body')).toBe('- Plain **strong**\n- one\n  - two\n- three');
  await expect(page.locator('.dk-stage g[data-id="e-body"]').first()).toContainText('three');
});

test('pasted words take the look of the slide, and a cited number stays one', async ({ page }) => {
  writeFileSync(
    join(engine.root, 'sample.deck/facts.json'),
    JSON.stringify({ hours: { value: 1900, unit: 'hours' } }),
  );
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 2,
    set: [{ id: 'e-body', type: 'text', zone: 'main', text: 'We free {{fact:hours}} a quarter' }],
  });
  const drawn = await open(page, 2, 'e-body');
  await expect(drawn).toContainText('1,900 hours');
  await drawn.dblclick({ force: true });
  await expect(words(page)).toHaveText('We free 1,900 hours a quarter');
  await words(page).evaluate((field) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/html', '<h1 style="color:red">, and more</h1><p>Next</p>');
    clipboardData.setData('text/plain', ', and more\nNext');
    getSelection()!.selectAllChildren(field);
    getSelection()!.collapseToEnd();
    field.dispatchEvent(
      new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
    );
  });
  await page.keyboard.press('Escape');
  await expect
    .poll(() => text(2, 'e-body'))
    .toBe('We free {{fact:hours}} a quarter, and more\nNext');
});

/** Type in the body of the second slide, from nothing. */
async function afresh(page: Page) {
  const drawn = await open(page, 2, 'e-body');
  await drawn.dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Backspace');
}

test('undo takes back bullets as well as words', async ({ page }) => {
  await afresh(page);
  // Cleared, it still has a line to type in.
  await page.keyboard.type('- one');
  await expect(words(page).locator('[data-level="1"]')).toHaveText('one');
  await page.keyboard.press('Enter');
  await page.keyboard.type('two');
  await page.keyboard.press('Tab');
  await expect(words(page).locator('[data-level="2"]')).toHaveText('two');
  await page.keyboard.press('Control+z');
  await expect(words(page).locator('[data-level="1"]')).toHaveText(['one', 'two']);
  await page.keyboard.press('Control+Shift+z');
  await expect(words(page).locator('[data-level="2"]')).toHaveText('two');
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-body')).toBe('- one\n  - two');
});

test('words cut and pasted in the field keep their look, and a pasted list is a list', async ({
  page,
}) => {
  await afresh(page);
  await page.keyboard.type('plain ');
  await page.keyboard.press('Control+b');
  await page.keyboard.type('strong');
  await page.keyboard.press('Control+b');
  const send = (kind: 'cut' | 'paste', data: Record<string, string>) =>
    words(page).evaluate(
      (field, [kind, data]) => {
        const clipboardData = new DataTransfer();
        for (const [type, value] of Object.entries(data)) clipboardData.setData(type, value);
        const e = new ClipboardEvent(kind, { clipboardData, bubbles: true, cancelable: true });
        field.dispatchEvent(e);
        return Object.fromEntries(clipboardData.types.map((t) => [t, clipboardData.getData(t)]));
      },
      [kind, data] as const,
    );
  for (let i = 0; i < 6; i++) await page.keyboard.press('Shift+ArrowLeft');
  const held = await send('cut', {});
  expect(held['text/plain']).toBe('strong');
  await page.keyboard.press('Home');
  await send('paste', held);
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await send('paste', { 'text/plain': '- one\n  - two\n' });
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-body')).toBe('**strong**plain \n- one\n  - two');

  // Lines copied with the end of the last one bring one empty line, not two.
  await page.locator('.dk-stage g[data-id="e-body"]').first().dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await send('paste', { 'application/x-deck-markup': 'one\n' });
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-body')).toBe('one\n');
});

test('a press beside the words stays in the field, and loose marks do not move the bold', async ({
  page,
}) => {
  await afresh(page);
  await page.keyboard.type('a ** b c');
  const box = (await page.locator('.dk-retype').boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height - 20);
  await expect(words(page)).toBeFocused();
  await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press('Control+b');
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-body')).toBe('a  b **c**');
});

test('plain words typed over marked ones leave the rest its look', () => {
  const was = 'Automating intake frees 1,900 hours a quarter';
  const line = 'Automating intake frees **1,900 hours** a quarter';
  const typed = (now: string) => retyped(line, was, now);
  expect(typed(was.replace('quarter', 'year'))).toBe(line.replace('quarter', 'year'));
  expect(typed(was.replace('1,900', '2,100'))).toBe(line.replace('1,900', '2,100'));
  expect(typed('It frees 1,900 hours a quarter')).toBe('It frees **1,900 hours** a quarter');
  expect(typed('A new title')).toBe('A new title');
  expect(typed('')).toBe('');
  expect(typed('New hats')).toBe('New hats');
  expect(retyped('**Claims** wait', 'Claims wait', 'Costs rise')).toBe('Costs rise');
  expect(retyped('**Claims** wait', 'Claims wait', 'Claim wait')).toBe('**Claim** wait');
  expect(retyped('**Claims wait**', 'Claims wait', '')).toBe('');
  expect(retyped('- Pay **claims** now', 'Pay claims now', 'Pay claims soon')).toBe(
    '- Pay **claims** soon',
  );
});

/** A new slide, whose title has the first words typed. */
async function newSlide(page: Page) {
  await open(page, 1, 'e-title');
  await page.getByRole('button', { name: 'New slide', exact: true }).click();
  await expect(page.locator('.dk-stage g[data-id="e-main"]')).toBeVisible();
}

test('a press or Tab goes on from the title to the next box', async ({ page }) => {
  await newSlide(page);
  await page.keyboard.type('The fair pays for itself');
  // One press keeps the title, and what is typed next goes in the box pressed.
  await page.locator('.dk-stage g[data-id="e-main"]').first().click({ force: true });
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-main');
  await page.keyboard.type('Stalls');
  await page.keyboard.press('Shift+Tab');
  await expect(words(page)).toHaveText('The fair pays for itself');
  await page.keyboard.type(' again');
  await page.keyboard.press('Tab');
  await expect(words(page)).toHaveText('Stalls');
  await page.keyboard.type(' and tents');
  // After the last box the typing is over, on the slide.
  await page.keyboard.press('Tab');
  await expect(words(page)).toHaveCount(0);
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect.poll(() => text(2, 'e-title')).toBe('The fair pays for itself again');
  await expect.poll(() => text(2, 'e-main')).toBe('- Stalls and tents');
});

test('an input method writes in an empty box without a press first', async ({ page }) => {
  await newSlide(page);
  const keys = await page.context().newCDPSession(page);
  const compose = async (steps: string[], word: string) => {
    for (const text of steps)
      await keys.send('Input.imeSetComposition', {
        text,
        selectionStart: text.length,
        selectionEnd: text.length,
      });
    await keys.send('Input.insertText', { text: word });
  };
  await keys.send('Input.imeSetComposition', {
    text: '\u306b',
    selectionStart: 1,
    selectionEnd: 1,
  });
  await expect(page.locator('.dk-catch')).toHaveCSS('opacity', '1');
  await expect(page.locator('.dk-catch')).toHaveText('\u306b');
  await compose(['\u306b\u307b\u3093'], '\u65e5\u672c');
  await expect(words(page)).toHaveText('\u65e5\u672c');
  await page.locator('.dk-stage g[data-id="e-main"]').first().click({ force: true });
  await compose(['\u306b', '\u306b\u307b\u3093'], '\u65e5\u672c');
  await expect(words(page)).toHaveText('\u65e5\u672c');
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-title')).toBe('\u65e5\u672c');
  await expect.poll(() => text(2, 'e-main')).toBe('- \u65e5\u672c');
});

test('settled syllables stay together, and go where they were begun', async ({ page }) => {
  await newSlide(page);
  const keys = await page.context().newCDPSession(page);
  const write = (text: string) =>
    keys.send('Input.imeSetComposition', { text, selectionStart: 1, selectionEnd: 1 });
  // In Korean the key that settles one syllable begins the next.
  await write('\ud55c');
  await keys.send('Input.insertText', { text: '\ud55c' });
  await write('\uae00');
  await keys.send('Input.insertText', { text: '\uae00' });
  await expect(words(page)).toHaveText('\ud55c\uae00');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Escape');
  // A press elsewhere in the middle of a word leaves it in the box it was for.
  await write('\ub9d0');
  await page.locator('.dk-stage g[data-id="e-title"]').first().click({ force: true });
  await expect.poll(() => text(2, 'e-main')).toBe('\ub9d0');
  await expect.poll(() => text(2, 'e-title')).toBe('\ud55c\uae00');
  await expect(page.locator('.dk-selection')).toHaveAttribute('data-element', 'e-title');
  await expect(page.locator('.dk-catch')).toBeFocused();
});

test('Tab goes on from an empty shape too', async ({ page }) => {
  await open(page, 5, 'e-b');
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 5,
    set: [
      {
        id: 'e-new',
        type: 'shape',
        shape: 'rect',
        box: { x: 1, y: 6, w: 2, h: 0.8 },
      },
    ],
  });
  const shape = page.locator('.dk-stage g[data-id="e-new"]').first();
  await expect(shape).toBeAttached();
  await shape.dblclick({ force: true });
  await page.keyboard.type('Step');
  const before = await page.evaluate(() => document.querySelector('.dk-typing')?.textContent);
  expect(before).toBe('Step');
  await page.keyboard.press('Shift+Tab');
  await expect(words(page)).not.toHaveText('Step');
  await page.keyboard.press('Tab');
  await expect(words(page)).toHaveText('Step');
});

test('words typed as the canvas stops stay, and are saved once it is back', async ({ page }) => {
  const drawn = await open(page, 2, 'e-title');
  await drawn.dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Claims wait ');
  engine.crash();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await page.keyboard.type('two days');
  await page.keyboard.press('Escape');
  await expect(words(page)).toHaveCount(0);
  await expect(drawn).toContainText('Claims wait two days');
  engine = await Engine.in(engine.root);
  await expect.poll(() => text(2, 'e-title'), { timeout: 15_000 }).toBe('Claims wait two days');
  await expect(drawn).toContainText('Claims wait two days');
});

test('words that are being typed when the page is closed are kept', async ({ page }) => {
  const drawn = await open(page, 2, 'e-title');
  await drawn.dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Claims wait two days');
  await page.reload();
  await expect.poll(() => text(2, 'e-title')).toBe('Claims wait two days');
  // While the canvas is away they cannot be, so the browser asks first.
  const asked: string[] = [];
  page.on('dialog', (dialog) => {
    asked.push(dialog.type());
    void dialog.dismiss();
  });
  await page.locator('.dk-thumb').nth(1).click();
  await drawn.dblclick({ force: true });
  await page.keyboard.type(' now');
  engine.crash();
  await expect(page.locator('.dc-connection')).toHaveText('Offline');
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => asked).toEqual(['beforeunload']);
  await expect(words(page)).toContainText('Claims wait two days now');
});

test('lines break in the same places while they are typed and afterwards', async ({ page }) => {
  await newSlide(page);
  const typed =
    'We need 4,000 to run the fair - stalls and tents cost 2,400 more and sound well-known';
  await page.keyboard.type(typed);
  const last = page.locator('.dk-stage g[data-id="e-title"] text').last();
  const box = (await page.locator('.dk-retype').boundingBox())!;
  const breaks = await words(page).evaluate((field) => {
    const range = document.createRange();
    range.selectNodeContents(field.firstElementChild!.firstChild!);
    return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
  });
  await page.keyboard.press('Escape');
  await expect(last).toBeVisible();
  const lines = page.locator('.dk-stage g[data-id="e-title"] text');
  await expect(lines).toHaveCount(breaks);
  for (const line of await lines.all()) {
    const at = (await line.boundingBox())!;
    expect(at.x + at.width).toBeLessThanOrEqual(box.x + box.width + 1);
  }
  // As wide as the deck model measured it: the page's own choices of letters are not the slide's.
  expect(await lines.first().evaluate((t) => getComputedStyle(t).fontFeatureSettings)).toBe(
    'normal',
  );
});

test('picked words take the accent color, and lines become a list, from the toolbar', async ({
  page,
}) => {
  await afresh(page);
  await page.keyboard.type('one two three');
  const bar = page.getByRole('toolbar', { name: 'What is selected' });
  const accent = bar.getByRole('button', { name: 'Accent color' });
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await accent.click();
  await expect(accent).toHaveAttribute('aria-pressed', 'true');
  await expect(words(page).locator('[data-accent]')).toHaveText('three');
  // Part of it again, from the keys, and undone like any other change.
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press('Shift+ArrowLeft');
  await page.keyboard.press('Control+Shift+H');
  await expect(words(page).locator('[data-accent]')).toHaveText('thr');
  await page.keyboard.press('Control+z');
  await expect(words(page).locator('[data-accent]')).toHaveText('three');
  // With only a caret it is the word that is in, and typing goes on there.
  await page.keyboard.press('Home');
  await page.keyboard.press('ArrowRight');
  await accent.click();
  await page.keyboard.type('x');
  await expect(words(page).locator('[data-accent]').first()).toHaveText('oxne');
  await page.keyboard.press('Backspace');
  await accent.click();
  await expect(words(page).locator('[data-accent]')).toHaveText('three');
  const bold = bar.getByRole('button', { name: 'Bold' });
  await bold.click();
  await expect(bold).toHaveAttribute('aria-pressed', 'true');
  await bold.click();
  await expect(bold).toHaveAttribute('aria-pressed', 'false');
  // Part of a word bold is still one word.
  await page.keyboard.press('Shift+ArrowRight');
  await page.keyboard.press('Control+b');
  await page.keyboard.press('ArrowLeft');
  await accent.click();
  await expect
    .poll(async () => (await words(page).locator('[data-accent]').allTextContents()).join(''))
    .toBe('onethree');
  await accent.click();
  await page.keyboard.press('Shift+ArrowRight');
  await page.keyboard.press('Control+b');
  const list = bar.getByRole('button', { name: 'Bulleted list' });
  await list.click();
  await page.keyboard.press('Home');
  await expect(list).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('Backspace');
  await expect(list).toHaveAttribute('aria-pressed', 'false');
  await list.click();
  await page.keyboard.press('End');
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await bar.getByRole('button', { name: 'Bold' }).click();
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-body')).toBe('- one two **[[three]]**');
});

test('a title too long for its box is made to fit with one press', async ({ page }) => {
  await newSlide(page);
  await page.keyboard.insertText('A title about the claims and the queues '.repeat(5).trim());
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Make it fit' }).click();
  await expect(page.getByRole('button', { name: 'Make it fit' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Text size, 16' })).toBeVisible();
  await expect(page.locator('.dk-catch')).toBeFocused();
  await page.keyboard.press('Control+z');
  await expect(page.getByRole('button', { name: 'Make it fit' })).toBeVisible();
});

test('words written from the right begin there', async ({ page }) => {
  const own = await Engine.start();
  try {
    const { link } = await own.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
    const { slide } = await own.tool<{ slide: { id: string; elements: { id: string }[] } }>(
      'read_slide',
      { path: 'sample.deck', slide: 2 },
    );
    const title = slide.elements.find((e) => e.id === 'e-title') ?? slide.elements[0]!;
    await own.tool('edit_slide', {
      path: 'sample.deck',
      slide: slide.id,
      mode: 'direct',
      set: [{ ...title, text: 'זמן ההמתנה ירד ל-12 ימים.' }],
    });
    await page.goto(link);
    await page.locator('.dk-thumb').nth(1).click();
    const words = page.locator(`.dk-editor g[data-id="${title.id}"] text`).first();
    await expect(words).toHaveAttribute('text-anchor', 'end');
    const box = (await words.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await expect(page.getByRole('radio', { name: 'Right', exact: true })).toBeChecked();
  } finally {
    await own.stop();
  }
});

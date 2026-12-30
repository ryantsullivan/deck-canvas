import { expect, test, type Page } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

interface Element {
  id: string;
  type: string;
  text?: string;
  [field: string]: unknown;
}
const elements = async (n: number) =>
  (
    await engine.tool<{ slide: { elements: Element[] } }>('read_slide', {
      path: 'sample.deck',
      slide: n,
    })
  ).slide.elements;
const text = async (n: number, id: string) => (await elements(n)).find((e) => e.id === id)?.text;

const words = (page: Page) => page.getByRole('textbox', { name: 'Text' });
const undo = (page: Page) => page.getByRole('button', { name: 'Undo', exact: true });

async function open(page: Page, n = 1) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page
    .locator('.dk-thumb')
    .nth(n - 1)
    .click();
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

/** Paste as from another program, into the field that has the keys or on the slide. */
const paste = (page: Page, html: string, plain: string) =>
  page.evaluate(
    ([html, plain]) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData('text/html', html!);
      clipboardData.setData('text/plain', plain!);
      const to = document.activeElement?.matches('.dk-typing') ? document.activeElement : window;
      to.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
      );
    },
    [html, plain],
  );

test('words on the slide are kept at a pause, with the person still typing, as one step', async ({
  page,
}) => {
  await open(page);
  const before = await text(1, 'e-title');
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  await page.keyboard.press('End');
  await page.keyboard.type(' in');
  await expect.poll(() => text(1, 'e-title')).toBe(`${before} in`);
  await page.keyboard.type(' spring');
  await expect.poll(() => text(1, 'e-title')).toBe(`${before} in spring`);
  // The field is as it was, and only it shows the words.
  await expect(words(page)).toBeFocused();
  await expect(words(page)).toHaveText(`${before} in spring`);
  await expect(page.locator('.dk-stage g[data-id="e-title"] text').first()).toBeHidden();

  await page.keyboard.press('Enter');
  await undo(page).click();
  await expect.poll(() => text(1, 'e-title')).toBe(before);
  await expect(undo(page)).toBeDisabled();
});

test('a box emptied while typing waits again, and leaves nothing to undo', async ({ page }) => {
  await open(page);
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('Two');
  await expect.poll(() => text(2, 'e-title')).toBe('Two');
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  await expect
    .poll(async () => (await elements(2)).find((e) => e.id === 'e-title'))
    .toMatchObject({ type: 'placeholder', text: 'Title' });
  await page.keyboard.type('Three');
  await expect.poll(() => text(2, 'e-title')).toBe('Three');
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Escape');
  await expect.poll(() => text(2, 'e-title')).toBe('Title');
  // Only the new slide is left to take back.
  await undo(page).click();
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
});

test('the words of the person win when Claude changes the same box meanwhile', async ({ page }) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await open(page);
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Mine');
  await expect.poll(() => text(1, 'e-title')).toBe('Mine');
  const e = (await elements(1)).find((x) => x.id === 'e-title')!;
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 1,
    set: [{ ...e, text: 'Claude’s' }],
  });
  await expect(page.locator('.dk-thumb').first()).toContainText('Claude’s');
  await expect(words(page)).toHaveText('Mine');
  await page.keyboard.type(' again');
  await expect.poll(() => text(1, 'e-title')).toBe('Mine again');
  await page.keyboard.press('Enter');
  await expect.poll(() => text(1, 'e-title')).toBe('Mine again');
});

test('leaving a field does not take back what Claude wrote after the last word', async ({
  page,
}) => {
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  await open(page);
  const claude = async (words: string) => {
    const e = (await elements(1)).find((x) => x.id === 'e-title')!;
    await engine.tool('edit_slide', {
      path: 'sample.deck',
      slide: 1,
      set: [{ ...e, text: words }],
    });
  };
  await page.locator('.dk-stage g[data-id="e-title"]').first().dblclick({ force: true });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Mine');
  await expect.poll(() => text(1, 'e-title')).toBe('Mine');
  await claude('Theirs');
  await expect(page.locator('.dk-thumb').first()).toContainText('Theirs');
  await page.keyboard.press('Enter');
  await expect(words(page)).toHaveCount(0);
  await expect(page.locator('.dk-stage .dk-slide svg')).toContainText('Theirs');
  expect(await text(1, 'e-title')).toBe('Theirs');

  // And in the storyline, where a pause halfway keeps the look of the words replaced.
  await claude('Cut **costs** now');
  await expect(page.locator('.dk-thumb').first()).toContainText('costs');
  await page.keyboard.press('Alt+s');
  const title = page.getByRole('textbox', { name: 'Title of slide 1' });
  await expect(title).toHaveValue('Cut costs now');
  await title.press('End');
  for (let i = 0; i < 4; i++) await title.press('ArrowLeft');
  for (let i = 0; i < 5; i++) await title.press('Backspace');
  await expect.poll(() => text(1, 'e-title')).not.toContain('costs');
  await title.pressSequentially('spend');
  await expect.poll(() => text(1, 'e-title')).toBe('Cut **spend** now');
  await claude('Claude’s');
  await title.press('Tab');
  await expect(title).toHaveValue('Claude’s');
  expect(await text(1, 'e-title')).toBe('Claude’s');
});

test('a title in the storyline and a cell are kept at a pause, and Escape takes them back', async ({
  page,
}) => {
  await open(page, 3);
  const before = await text(3, 'e-title');
  // The storyline shows the words without their marks.
  const plain = before!.replaceAll('**', '');
  await page.keyboard.press('Alt+s');
  const title = page.getByRole('textbox', { name: 'Title of slide 3' });
  await title.press('End');
  await title.pressSequentially(' now ');
  await expect.poll(() => text(3, 'e-title')).toBe(`${before} now`);
  await expect(title).toHaveValue(`${plain} now `);
  await title.press('Escape');
  await expect.poll(() => text(3, 'e-title')).toBe(before);
  await expect(undo(page)).toBeDisabled();
  await page.keyboard.press('Alt+s');

  const chart = (await elements(3)).find((e) => e.type === 'chart')!;
  const value = async () =>
    (
      (await elements(3)).find((e) => e.id === chart.id) as unknown as {
        data: { rows: unknown[][] };
      }
    ).data.rows[1]![1];
  const was = await value();
  await page.locator(`.dk-stage g[data-id="${chart.id}"]`).first().click({ force: true });
  await page.keyboard.press('Alt+e');
  const cell = page.getByRole('textbox', { name: 'Row 2, column 2' });
  await cell.fill('123');
  await expect.poll(value).toBe(123);
  await expect(cell).toBeFocused();
  await page.keyboard.type('4');
  await expect.poll(value).toBe(1234);
  await expect(cell).toBeFocused();
  await cell.press('Enter');
  await undo(page).click();
  await expect.poll(value).toBe(was);
  await expect(undo(page)).toBeDisabled();
});

const LIST =
  '<p>Before <b>we</b> start</p><ul><li>One <strong>bold</strong> word</li><li>Two<ul><li>Under</li></ul></li></ul>';
const PLAIN = 'Before we start\n\nOne bold word\nTwo\nUnder';
const MARKED = 'Before **we** start\n- One **bold** word\n- Two\n  - Under';

test('a pasted list keeps its bullets, levels and bold, in the empty box for it', async ({
  page,
}) => {
  await open(page);
  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-stage g[data-id="e-main"]').first()).toBeVisible();
  await paste(page, LIST, PLAIN);
  await expect.poll(() => text(2, 'e-main')).toBe(MARKED);
  await expect(page.locator('.dk-selection[data-element="e-main"]')).toBeVisible();
  // One line is the title that typing there would have been.
  await page.keyboard.press('Escape');
  await paste(page, '<p><b>We need a tent</b></p>', 'We need a tent');
  await expect.poll(() => text(2, 'e-title')).toBe('We need a tent');
  expect(await elements(2)).toHaveLength(2);
  // With nothing left to fill it is a text of its own.
  await page.keyboard.press('Escape');
  await paste(page, '<ul><li>More</li></ul>', 'More');
  await expect.poll(async () => (await elements(2)).at(-1)!.text).toBe('- More');
  expect(await elements(2)).toHaveLength(3);
});

test('lists from word processors and numbered ones are read too', async ({ page }) => {
  await open(page);
  await page.keyboard.press('Alt+n');
  const body = page.locator('.dk-stage g[data-id="e-main"]').first();
  await expect(body).toBeVisible();
  await body.dblclick({ force: true });
  await expect(words(page)).toBeFocused();
  const item = (level: number, mark: string, words: string) =>
    `<p class=MsoListParagraph style='mso-list:l0 level${level} lfo1'><![if !supportLists]><span style='mso-list:Ignore'>${mark}<span>&nbsp;&nbsp; </span></span><![endif]>${words}</p>`;
  await paste(
    page,
    item(1, '·', 'First\r\nline') + item(2, 'o', '<b>Second</b>') + item(1, '3.', 'Third'),
    'x',
  );
  await expect(words(page).locator('[data-level]')).toHaveCount(2);
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => text(2, 'e-main')).toBe('- First line\n  - **Second**\n3. Third');

  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-thumb')).toHaveCount(9);
  await expect(body).toContainText('Text');
  await body.dblclick({ force: true });
  await expect(words(page)).toBeFocused();
  // A page in the browser that wraps everything in a bold that is not one.
  await paste(
    page,
    '<b style="font-weight:normal"><ol start="2"><li aria-level="1"><p><span style="font-weight:700">Plan</span></p></li><li aria-level="1"><p>Build</p></li></ol></b>',
    'x',
  );
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => text(3, 'e-main')).toBe('2. **Plan**\n3. Build');

  // What comes after a list is not in it, and code keeps its lines.
  await page.keyboard.press('Alt+n');
  await expect(page.locator('.dk-thumb')).toHaveCount(10);
  await expect(body).toContainText('Text');
  await paste(
    page,
    '<div><ul><li>One</li></ul>Closing words</div><pre><b>Total</b> 3\nPassed 2</pre>',
    'x',
  );
  await expect.poll(() => text(4, 'e-main')).toBe('- One\nClosing words\n**Total** 3\nPassed 2');
});

test('words written from the right begin there while they are typed', async ({ page }) => {
  await open(page);
  await page.keyboard.press('Alt+n');
  await page.keyboard.type('שלום');
  const side = () =>
    words(page).evaluate((field) => {
      const range = document.createRange();
      range.selectNodeContents(field.firstElementChild!);
      const [r, f] = [range.getClientRects()[0]!, field.getBoundingClientRect()];
      return r.left - f.left > f.right - r.right ? 'right' : 'left';
    });
  await expect.poll(side).toBe('right');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Hello');
  await expect.poll(side).toBe('left');
});

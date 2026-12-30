import { expect, test, type Page } from '@playwright/test';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const module = () => join(engine.root, 'sample.deck/diagrams/claim-flow.jsx');
const saved = (name: string) => {
  const file = join(engine.root, `sample.deck/${name}`);
  return existsSync(file)
    ? (JSON.parse(readFileSync(file, 'utf8')) as { threads: { anchor: unknown }[] })
    : null;
};

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(link);
  await page.locator('.dk-thumb').nth(5).click();
  await expect(drawn(page)).toContainText('Two days');
}

const drawn = (page: Page) => page.locator('.dk-stage .dk-slide svg').first();
/** The middle of some words in the drawing. */
async function middleOf(page: Page, words: string): Promise<[number, number]> {
  const box = (await drawn(page).getByText(words, { exact: true }).boundingBox())!;
  return [box.x + box.width / 2, box.y + box.height / 2];
}

test('a label is typed over in place, and only it changes in the drawing', async ({ page }) => {
  await open(page);
  const before = readFileSync(module(), 'utf8');
  const field = page.getByRole('textbox', { name: 'Text' });
  await page.mouse.dblclick(...(await middleOf(page, 'Two days')));
  await expect(field).toHaveValue('Two days');
  await field.fill('One day');
  await field.press('Enter');
  await expect(drawn(page)).toContainText('One day');
  const after = before.replace('>Two days<', '>One day<');
  expect(readFileSync(module(), 'utf8')).toBe(after);

  // Undo and redo go through the same module.
  await page.keyboard.press('Control+z');
  await expect.poll(() => readFileSync(module(), 'utf8')).toBe(before);
  await expect(drawn(page)).toContainText('Two days');
  await page.keyboard.press('Control+Shift+z');
  await expect.poll(() => readFileSync(module(), 'utf8')).toBe(after);
  await expect(drawn(page)).toContainText('One day');

  // From the keyboard: Enter for the first label, Tab for the next, Escape to leave one as it is.
  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Enter');
  await expect(field).toHaveValue('Intake');
  await page.keyboard.press('Tab');
  await expect(field).toHaveValue('Same day');
  await page.keyboard.type('Within the hour');
  await page.keyboard.press('Tab');
  await expect(field).toHaveValue('Assessment');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect(page.locator('.dk-part')).toHaveAttribute('data-part', 'assess');
  await expect(drawn(page)).toContainText('Within the hour');

  // A label Claude changed while it was open is left alone, and the page says so.
  await page.keyboard.press('Enter');
  await expect(field).toHaveValue('Assessment');
  writeFileSync(module(), readFileSync(module(), 'utf8').replace('>Assessment<', '>Review<'));
  await field.fill('Checking');
  await field.press('Enter');
  await expect(page.locator('.dk-note')).toHaveText(
    'The label was not changed: the label changed since.',
  );
  expect(readFileSync(module(), 'utf8')).toContain('>Review<');
});

test('a copied slide gets its own drawing when a label changes', async ({ page }) => {
  await open(page);
  const before = readFileSync(module(), 'utf8');
  await page.locator('.dk-thumb').nth(5).focus();
  await page.keyboard.press('Control+d');
  await expect(page.locator('.dk-thumb')).toHaveCount(8);
  await expect(page.locator('.dk-thumb').nth(6)).toHaveAttribute('aria-current', 'true');
  await page.mouse.dblclick(...(await middleOf(page, 'Two days')));
  const field = page.getByRole('textbox', { name: 'Text' });
  await field.fill('One day');
  // An undo right behind the change takes back that change.
  await field.press('Enter');
  await expect(drawn(page)).toContainText('One day');
  expect(readFileSync(module(), 'utf8')).toBe(before);
  await page.keyboard.press('Control+z');
  await expect(drawn(page)).toContainText('Two days');
  await expect(page.locator('.dk-thumb')).toHaveCount(8);
  // The edits before it can be undone too, though the diagram has its own drawing now.
  await page.keyboard.press('Control+z');
  await expect(page.locator('.dk-thumb')).toHaveCount(7);
  await page.keyboard.press('Control+Shift+z');
  await page.keyboard.press('Control+Shift+z');
  await page.locator('.dk-thumb').nth(6).click();
  await expect(drawn(page)).toContainText('One day');
  expect(readFileSync(module(), 'utf8')).toBe(before);
});

test('a comment is on a named part of a diagram', async ({ page }) => {
  await open(page);
  const rail = page.getByRole('complementary');
  const at = await middleOf(page, 'Payment');
  // The first press picks the diagram, the second the part under it.
  await page.mouse.click(...at);
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await expect(page.locator('.dk-part')).toHaveCount(0);
  await page.mouse.click(...at);
  await expect(page.locator('.dk-part')).toHaveAttribute('data-part', 'pay');
  const selection = await engine.tool<{ part: unknown }>('get_selection', { path: 'sample.deck' });
  expect(selection.part).toEqual({ id: 'pay', name: 'Payment' });

  await rail.getByRole('button', { name: 'Ask AI' }).click();
  await rail.getByRole('textbox', { name: 'Question for the AI' }).fill('Who signs here?');
  await rail.getByRole('button', { name: 'Ask AI' }).last().click();
  await expect(rail.locator('.dc-thread')).toContainText('Payment');
  await expect
    .poll(() => saved('comments.json')?.threads[0]?.anchor)
    .toEqual({ slide: 's-flow', element: 'e-flow', part: { id: 'pay', name: 'Payment' } });
  const { requests } = await engine.tool<{ requests: { part: unknown }[] }>('await_requests', {
    path: 'sample.deck',
    timeout_sec: 1,
  });
  expect(requests[0]!.part).toEqual({ id: 'pay', name: 'Payment' });

  // The part goes with Escape, and comes back with its thread.
  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-part')).toHaveCount(0);
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(page.locator('.dk-selection')).toHaveCount(0);
  await rail.locator('.dc-thread').click({ position: { x: 20, y: 12 } });
  await expect(page.locator('.dk-part')).toHaveAttribute('data-part', 'pay');
});

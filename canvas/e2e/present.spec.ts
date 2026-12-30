import { expect, test, type Page } from '@playwright/test';
import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Slide } from '../src/deck';
import { choicesFor } from '../src/Presenting';
import { back, forward, openAt, settled, startAt, stepsOf, waiting } from '../src/talk';
import { clock, elapsed } from '../src/link';
import { paragraphs } from '../src/markup';
import { Engine } from './engine';
import { adding, editSlide, slideFile, withAttr } from './files';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

const deck = { path: 'sample.deck' };

/** Change a slide's file before the deck is opened. */
function edit(slide: string, change: (html: string) => string) {
  editSlide(engine.root, slide, change);
}

/** A slide as the engine holds it. */
const slideNow = async (slide: string) =>
  (await engine.tool<{ slide: Slide }>('read_slide', { ...deck, slide })).slide;

async function open(page: Page) {
  const { link } = await engine.tool<{ link: string }>('open_deck', deck);
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg')).toBeVisible();
}

const onScreen = (page: Page) => page.locator('.dk-show-slide[data-state="on"] .dk-slide');

test('a talk goes step by step, and keeps its place when the deck changes', () => {
  const slide = (id: string, ...builds: number[]): Slide => ({
    id,
    layout: 'title-only',
    elements: [
      { id: 't', type: 'text' },
      ...builds.map((build, i) => ({ id: `e${i}`, type: 'text', build })),
    ],
  });
  const slides = [slide('a'), slide('b', 5, 2, 5), slide('c')];
  expect(stepsOf(slides[1]!)).toEqual([2, 5]);
  expect(waiting(slides[1]!, 0)).toEqual(['e0', 'e1', 'e2']);
  expect(waiting(slides[1]!, 1)).toEqual(['e0', 'e2']);
  expect(waiting(slides[1]!, 2)).toEqual([]);
  let at = openAt(slides, 0);
  const seen = [];
  for (let i = 0; i < 5; i++) seen.push(`${(at = forward(slides, at)).slide}${at.step}`);
  expect(seen).toEqual(['b0', 'b1', 'b2', 'c0', 'c0']);
  // Back onto a slide shows all of it.
  expect(back(slides, at)).toEqual({ slide: 'b', at: 1, step: 2 });
  // Its slide gone, the talk goes on with the one that took its place.
  expect(settled([slides[0]!, slides[2]!], { slide: 'b', at: 1, step: 1 }).slide).toBe('c');
  expect(settled([slides[0]!], { slide: 'c', at: 2, step: 0 }).slide).toBe('a');
  // A talk from a skipped slide starts at the next one that is shown.
  expect(startAt(slides, ['b'], 'b').slide).toBe('c');
  expect(startAt(slides, ['c'], 'c').slide).toBe('b');
  expect(startAt(slides, [], undefined).slide).toBe('a');
});

test('presenting fills the screen, follows the keys and ends where it was', async ({ page }) => {
  await engine.tool('skip_slide', { ...deck, slide: 's-hours' });
  await open(page);
  await page.locator('.dk-thumb').nth(1).click();
  await page.getByRole('button', { name: 'More ways to present' }).click();
  await page.getByRole('menuitem', { name: 'Present from this slide' }).click();
  const show = page.getByRole('dialog', { name: 'Presenting' });
  await expect(show).toBeFocused();
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(true);
  const said = show.getByRole('status');
  await expect(said).toContainText('Slide 2 of 6: ');

  // The skipped slide is left out.
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-mix');
  await page.keyboard.press('PageUp');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  await page.keyboard.press('End');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-next');
  await page.keyboard.press('Space');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-next');
  await page.keyboard.press('Home');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-cover');
  await page.keyboard.type('4');
  await page.keyboard.press('Enter');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-steps');

  // A blank screen, and the first key after it brings the slide back.
  await page.keyboard.press('b');
  await expect(page.locator('.dk-show-blank')).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('.dk-show-blank')).toHaveCount(0);
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-steps');

  // Presses move too, and the controls come with the pointer.
  await page.mouse.click(1000, 3);
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-flow');
  await page.mouse.click(50, 300);
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-steps');
  await show.getByRole('button', { name: 'Next' }).click();
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-flow');
  await expect(show).toBeFocused();
  // Claude knows which slide is on screen.
  await expect
    .poll(async () => JSON.stringify(await engine.tool('get_selection', deck)))
    .toContain('s-flow');

  await page.keyboard.press('Escape');
  await expect(show).toHaveCount(0);
  await expect(page.locator('.dk-stage .dk-slide').first()).toHaveAttribute('data-slide', 's-flow');
  await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(false);
});

test('no key of the talk changes the deck, and a change to the deck shows in the talk', async ({
  page,
}) => {
  await open(page);
  const thumbs = page.locator('.dk-thumb');
  await expect(thumbs).toHaveCount(7);
  await page.keyboard.press('Control+Shift+Enter');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-cover');
  for (const key of ['Alt+n', 'Alt+Shift+d', 'Alt+Backspace', 'Control+a', 'Control+x', 'Delete'])
    await page.keyboard.press(key);
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-cover');
  await expect(thumbs).toHaveCount(7);

  await engine.tool('set_mode', { ...deck, mode: 'direct' });
  await engine.tool('edit_slide', {
    ...deck,
    slide: 's-cover',
    set: [{ id: 'e-title', zone: 'title', type: 'text', text: 'Claims in three days' }],
  });
  await expect(onScreen(page)).toContainText('Claims in three days');
  await expect(thumbs).toHaveCount(7);

  // A slide that moves and then goes is followed by the one after it.
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  await engine.tool('reorder_slides', {
    ...deck,
    order: ['s-cover', 's-hours', 's-mix', 's-steps', 's-why', 's-flow', 's-next'],
  });
  await expect(page.locator('.dk-show-count')).toHaveText('5 of 7');
  await engine.tool('skip_slide', { ...deck, slide: 's-why' });
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-flow');
});

test('transitions play, steps appear one by one, and reduced motion plays none', async ({
  page,
}) => {
  edit('s-why', (html) =>
    withAttr(
      'e-body',
      'data-step="1"',
    )(html).replace('<section ', '<section data-transition="push 1500" '),
  );
  edit('s-hours', (html) => html.replace('<section ', '<section data-transition="fade 99999" '));
  await open(page);
  const animation = () =>
    onScreen(page).evaluate((e) => {
      const style = getComputedStyle(e.parentElement!);
      return `${style.animationName} ${style.animationDuration}`;
    });
  const id = 'e-body';
  const step = onScreen(page).locator(`[data-id="${id}"]`);

  await page.keyboard.press('Control+Enter');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-cover');
  expect(await animation()).toMatch(/^none/);
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  expect(await animation()).toBe('dk-show-in 1.5s');
  await expect(step).toHaveCSS('opacity', '0');
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  await expect(step).toHaveCSS('opacity', '1');
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-hours');
  expect(await animation()).toBe('dk-show-fade 2s');
  await page.keyboard.press('ArrowLeft');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');
  await expect(step).toHaveCSS('opacity', '1');
  // What was on a slide stays on it while it goes.
  await page.keyboard.press('Home');
  const left = page.locator(`.dk-show-slide[data-state="left"] [data-id="${id}"]`);
  await expect(left).toHaveCSS('opacity', '1');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowLeft');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.keyboard.press('ArrowRight');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-hours');
  expect(await animation()).toMatch(/^none/);
});

test('a timer keeps its time through a pause, and notes read as the deck model reads them', () => {
  expect(clock(elapsed({ held: 61_000, since: null }, 5))).toBe('01:01');
  expect(clock(elapsed({ held: 1000, since: 10_000 }, 3_610_999))).toBe('1:00:01');
  expect(paragraphs('Say **nine** days\n  - then [[stop]]')).toEqual([
    {
      bullet: 0,
      runs: [
        { text: 'Say ', bold: false },
        { text: 'nine', bold: true },
        { text: ' days', bold: false },
      ],
    },
    { bullet: 2, runs: [{ text: 'then stop', bold: false }] },
  ]);
});

/** Start a talk with the presenter view from the first slide. */
async function openBoth(page: Page): Promise<Page> {
  const popup = page.waitForEvent('popup');
  await page.keyboard.press('Alt+Shift+S');
  const view = await popup;
  await expect(view.getByRole('main', { name: 'Presenter view' })).toBeVisible();
  // A button says which key does the same.
  await view.getByRole('button', { name: 'Blank screen' }).hover();
  await expect(view.getByRole('tooltip')).toContainText('Blank screen');
  await expect(view.locator('.dc-tooltip kbd').first()).toHaveText('B');
  return view;
}

test('both windows stay in step through a deck of 30 slides', async ({ page }) => {
  const folder = join(engine.root, 'sample.deck');
  const file = join(folder, 'deck.json');
  const json = JSON.parse(readFileSync(file, 'utf8')) as { slides: string[] };
  while (json.slides.length < 30) {
    const id = `s-more${json.slides.length}`;
    copyFileSync(slideFile(engine.root, 's-why'), slideFile(engine.root, id));
    json.slides.push(id);
  }
  writeFileSync(file, JSON.stringify(json));
  await open(page);
  const view = await openBoth(page);
  const now = view.locator('.dk-presenter-now .dk-slide');
  const next = view.locator('.dk-presenter-next .dk-slide');
  for (const [i, id] of json.slides.entries()) {
    await expect(onScreen(page)).toHaveAttribute('data-slide', id);
    await expect(now).toHaveAttribute('data-slide', id);
    if (json.slides[i + 1]) await expect(next).toHaveAttribute('data-slide', json.slides[i + 1]!);
    else await expect(view.getByText('This is the last slide.')).toBeVisible();
    // Either window moves the talk.
    if (i < 29) await (i % 2 ? page : view).keyboard.press('ArrowRight');
  }
});

test('the presenter view has the notes, the steps, a timer and a pointer', async ({ page }) => {
  edit('s-why', withAttr('e-body', 'data-step="1"'));
  await open(page);
  const view = await openBoth(page);
  const errors: string[] = [];
  view.on('pageerror', (e) => errors.push(e.message));
  // The slides window waits to be moved to the other screen before it fills it.
  await expect(page.locator('.dk-show-controls')).toContainText('then press F');
  const notes = view.getByRole('region', { name: 'Speaker notes' });
  await expect(notes).toContainText('No notes for this slide.');

  // The keys still move the talk after a press on a button.
  await view.getByRole('button', { name: 'Larger notes' }).click();
  await view.keyboard.press('Space');
  await expect(view.getByRole('heading', { name: 'Slide 2 of 7, step 0 of 1' })).toBeVisible();
  await engine.tool('set_notes', { ...deck, slide: 's-why', notes: '**Pause.**\n- Nine days' });
  await expect(notes.locator('strong')).toHaveText('Pause.');
  await expect(notes.locator('[data-bullet]')).toHaveText('Nine days');
  await view.keyboard.press('PageDown');
  await expect(view.getByRole('heading', { name: 'Slide 2 of 7, step 1 of 1' })).toBeVisible();

  // The timer runs, and holds while paused.
  const timer = view.getByRole('timer');
  await expect(timer).not.toHaveText('00:00');
  await view.getByRole('button', { name: 'Pause' }).click();
  await expect(view.getByRole('button', { name: 'Resume' })).toBeVisible();
  await view.keyboard.press('r');
  await expect(timer).toHaveText('00:00');

  // The pointer shows on the audience's slide where the presenter holds it.
  await view.keyboard.press('l');
  const frame = (await view.locator('.dk-presenter-slide').boundingBox())!;
  await view.mouse.move(frame.x + frame.width / 4, frame.y + frame.height / 2);
  const dot = page.locator('.dk-show .dk-pointer');
  await expect(dot).toHaveAttribute('style', /left: 25(\.\d+)?%; top: 50/);
  await view.keyboard.press('l');
  await expect(dot).toHaveCount(0);

  // Up and Down scroll long notes.
  await engine.tool('set_notes', { ...deck, slide: 's-why', notes: 'A line.\n'.repeat(60) });
  await expect(notes.locator('p')).toHaveCount(61);
  await notes.focus();
  await view.keyboard.press('ArrowDown');
  await expect.poll(() => notes.evaluate((e) => e.scrollTop)).toBeGreaterThan(0);
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-why');

  await view.keyboard.press('b');
  await expect(page.locator('.dk-show-blank')).toBeVisible();
  await expect(view.getByText('The screen is black.')).toBeVisible();
  await view.getByRole('combobox', { name: 'Go to slide' }).selectOption('4');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-steps');
  await expect(page.locator('.dk-show-blank')).toHaveCount(0);

  // A list left as it was does not keep the keys a clicker sends.
  await view.getByRole('combobox', { name: 'Go to slide' }).focus();
  await view.keyboard.press('PageDown');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-flow');
  await view.keyboard.press('PageUp');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-steps');

  // Loaded again, it joins the talk where it is, with its timer.
  await view.reload();
  await expect(view.getByRole('heading', { name: 'Slide 5 of 7' })).toBeVisible();
  await expect(timer).toHaveText('00:00');
  await view.keyboard.press('ArrowLeft');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-mix');

  // Leaving full screen keeps the talk, as the presenter view goes on.
  await page.bringToFront();
  await page.keyboard.press('f');
  await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(true);
  // The controls go by themselves, with no pointer over the slides.
  await expect(page.locator('.dk-show')).not.toHaveAttribute('data-awake', /./);
  await page.evaluate(() => document.exitFullscreen());
  await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(false);
  await expect(page.getByRole('dialog', { name: 'Presenting' })).toBeVisible();

  expect(errors).toEqual([]);
  const closed = view.waitForEvent('close');
  // The press closes the window it is in, sometimes before the click itself has returned.
  await Promise.all([
    closed,
    view
      .getByRole('button', { name: 'End' })
      .click()
      .catch((e: Error) => {
        if (!view.isClosed()) throw e;
      }),
  ]);
  await expect(page.getByRole('dialog', { name: 'Presenting' })).toHaveCount(0);
});

test('the presenter view says when the slides window has gone', async ({ page }) => {
  await open(page);
  const view = await openBoth(page);
  await page.reload();
  await expect(view.getByRole('alert')).toContainText('was closed');
});

test('Escape in the presenter view ends the talk', async ({ page }) => {
  await open(page);
  const view = await openBoth(page);
  const closed = view.waitForEvent('close');
  // The key closes the window it is in, sometimes before the press itself has returned.
  await Promise.all([
    closed,
    view.keyboard.press('Escape').catch((e: Error) => {
      if (!view.isClosed()) throw e;
    }),
  ]);
  await expect(page.getByRole('dialog', { name: 'Presenting' })).toHaveCount(0);
});

test('a blocked presenter view is said, and the talk goes on', async ({ page }) => {
  await page.addInitScript(() => (window.open = () => null));
  await open(page);
  await page.keyboard.press('Alt+Shift+S');
  await expect(page.locator('.dk-show-controls')).toContainText('Allow pop-ups');
  await expect(onScreen(page)).toHaveAttribute('data-slide', 's-cover');
});

test('the steps offered are ones that change something', () => {
  const e = (id: string, build?: number) => ({ id, type: 'text', ...(build ? { build } : {}) });
  const slide = { id: 's', layout: 'x', elements: [e('a', 1), e('b', 3), e('c')] };
  const [a, b, c] = slide.elements;
  expect(choicesFor(slide, [c!])).toEqual([1, 3, 4]);
  expect(choicesFor(slide, [a!])).toEqual([1, 3, 4]);
  expect(choicesFor(slide, [b!])).toEqual([1, 3]);
});

test('an element the layout leaves out is not a step', async ({ page }) => {
  edit(
    's-next',
    adding(`<p id="gone" data-zone="no-such-zone" data-step="1">Never drawn</p>
<connector id="tied" from="gone" to="480 480" data-step="2"></connector>
<connector id="chained" from="tied" to="480 480" data-step="2"></connector>
<div id="held" data-box="672 480 96 96" data-group data-step="1">
<p id="lost" data-zone="no-such-zone" data-step="1">Nor this</p>
</div>
<div id="there" data-box="96 480 96 96" data-shape="rect" data-step="3"></div>`),
  );
  await open(page);
  await page.locator('.dk-thumb').last().click();
  await page.locator('.dk-stage g[data-id="there"]').first().click({ force: true });
  await expect(
    page.getByRole('combobox', { name: 'Appears' }).locator('option:checked'),
  ).toHaveText('On step 1');
  await page.keyboard.press('Control+Enter');
  const there = onScreen(page).locator('[data-id="there"]').first();
  await expect(there).toHaveCSS('opacity', '0');
  await page.keyboard.press('ArrowRight');
  await expect(there).toHaveCSS('opacity', '1');
});

test('a chart waits for its step with its title and source, and a group comes in whole', async ({
  page,
}) => {
  edit('s-hours', withAttr('e-chart', 'data-step="1"'));
  edit(
    's-next',
    adding(`<div id="g" data-box="96 480 384 96" data-group>
<div id="g1" data-box="96 480 96 96" data-shape="rect" data-step="1"></div>
<div id="g2" data-box="384 480 96 96" data-shape="rect" data-step="2"></div>
</div>`),
  );
  await open(page);
  await page.locator('.dk-thumb').nth(2).click();
  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Control+Enter');
  const parts = onScreen(page).locator('[data-id*="#"]');
  await expect(parts).toHaveCount(2);
  for (const part of await parts.all()) await expect(part).toHaveCSS('opacity', '0');
  await page.keyboard.press('ArrowRight');
  for (const part of await parts.all()) await expect(part).toHaveCSS('opacity', '1');
  await page.keyboard.press('Escape');

  await page.locator('.dk-thumb').last().click();
  await page.locator('.dk-stage g[data-id="g"]').first().click({ force: true });
  const appears = page.getByRole('combobox', { name: 'Appears' });
  await expect(appears).toHaveValue('mixed');
  await appears.selectOption('On step 1');
  type Group = Slide['elements'][number] & { children: { build?: number }[] };
  const read = async () => (await slideNow('s-next')).elements.at(-1) as Group;
  await expect.poll(async () => (await read()).build).toBe(1);
  expect((await read()).children.map((c) => c.build)).toEqual([undefined, undefined]);
});

test('a person chooses the transition of a slide and the steps its elements appear on', async ({
  page,
}) => {
  await open(page);
  await page.locator('.dk-thumb').nth(1).click();
  const main = 'e-body';
  await page.getByRole('combobox', { name: 'Transition' }).selectOption('Fade');
  await expect.poll(async () => (await slideNow('s-why')).transition).toEqual({ kind: 'fade' });

  await page.locator(`.dk-stage g[data-id="${main}"]`).first().click({ force: true });
  await page.getByRole('combobox', { name: 'Appears' }).selectOption('On step 1');
  await expect.poll(async () => (await slideNow('s-why')).elements[1]!.build).toBe(1);
  // A later element can come in with it, or after it.
  await page.keyboard.press('Escape');
  await page.locator('.dk-stage g[data-id]').first().click({ force: true });
  await expect(page.getByRole('combobox', { name: 'Appears' }).locator('option')).toHaveText([
    'With the slide',
    'On step 1',
    'On step 2',
  ]);

  await page.locator('.dk-editor').focus();
  await page.keyboard.press('Control+Enter');
  const step = onScreen(page).locator(`[data-id="${main}"]`);
  await expect(step).toHaveCSS('opacity', '0');
  await page.keyboard.press('ArrowRight');
  await expect(step).toHaveCSS('opacity', '1');
  await page.keyboard.press('Escape');

  await page.locator('.dk-thumb').nth(1).click();
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await slideNow('s-why')).elements[1]!.build).toBeUndefined();
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await slideNow('s-why')).transition).toBeUndefined();
});

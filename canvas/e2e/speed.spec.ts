// The speed that deck-canvas promises, on a deck of 120 slides that are nearly all dense pages: how soon the
// first slide shows, and how long each thing a person does takes to show on the screen.
import { expect, test, type Page } from '@playwright/test';
import { copyFileSync, cpSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { slideFile } from './files';

const SLIDES = 120;
/** The targets are for a person's own computer; a hosted one that runs the checks is about half as fast. */
const ROOM = process.env.CI ? 2 : 1;
const deck = { path: 'sample.deck' };
/** Pages of rows and grids, by where they stand in the deck. */
const status = 1;

let engine: Engine;
let link: string;
test.beforeAll(async () => {
  engine = await Engine.start();
  const folder = join(engine.root, 'sample.deck');
  const file = join(folder, 'deck.json');
  const made = JSON.parse(readFileSync(file, 'utf8')) as { slides: string[] };
  const pages = ['s-status', 's-journey', 's-swimlane'];
  for (const id of pages)
    cpSync(join('e2e/pages.deck/slides', `${id}.html`), slideFile(engine.root, id));
  const charts = made.slides.slice(2, 5);
  const from = [...pages, ...charts];
  made.slides = [...from];
  for (let i = from.length; i < SLIDES; i += 1) {
    const id = `${from[i % from.length]}-${i}`;
    copyFileSync(slideFile(engine.root, from[i % from.length]!), slideFile(engine.root, id));
    made.slides.push(id);
  }
  writeFileSync(file, JSON.stringify(made));
  ({ link } = await engine.tool<{ link: string }>('open_deck', deck));
});
test.afterAll(() => engine.stop());

interface Speed {
  /** When the first slide was drawn. */
  first?: number;
  /** When every slide in view of the filmstrip had its picture. */
  strips?: number;
  /** The longest time between two frames since the last `reset`. */
  gap: number;
  /** From the last press or key to the frame after what `until` waits for. */
  took?: number;
  /** The longest that a slide in view of the filmstrip had no picture. */
  blank: number;
  /** What scrolls the filmstrip. */
  strip(): Element | null;
  reset(): void;
  until(what: () => boolean): Promise<number>;
}
declare global {
  interface Window {
    speed: Speed;
  }
}

/** Keep time in the page itself, so that what the test does around it does not count. */
async function watch(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() => {
    let last = performance.now();
    const empty = new Map<Element, number>();
    let pressed = 0;
    const speed: Speed = {
      gap: 0,
      blank: 0,
      strip() {
        let at = document.querySelector('.dk-filmstrip ol') as Element | null;
        while (at && at.scrollHeight <= at.clientHeight + 1) at = at.parentElement;
        return at;
      },
      reset() {
        this.gap = 0;
        this.blank = 0;
        empty.clear();
        last = performance.now();
      },
      until: (what) =>
        new Promise((resolve) => {
          const look = () => {
            // The frame it is in has to be painted too.
            if (pressed > 0 && what())
              requestAnimationFrame(() => {
                const at = performance.now() - pressed;
                pressed = 0;
                resolve(at);
              });
            else requestAnimationFrame(look);
          };
          look();
        }),
    };
    window.speed = speed;
    for (const kind of ['pointerdown', 'keydown'])
      addEventListener(kind, (e) => (pressed = e.timeStamp), true);
    const frame = () => {
      const now = performance.now();
      speed.gap = Math.max(speed.gap, now - last);
      last = now;
      if (speed.first === undefined && document.querySelector('.dk-stage .dk-slide svg'))
        speed.first = now;
      const strip = window.speed.strip()?.getBoundingClientRect();
      if (strip && speed.first !== undefined)
        for (const t of document.querySelectorAll('.dk-thumb')) {
          const r = t.getBoundingClientRect();
          const bare = r.bottom > strip.top && r.top < strip.bottom && !t.querySelector('svg');
          if (!bare) empty.delete(t);
          else {
            if (!empty.has(t)) empty.set(t, now);
            speed.blank = Math.max(speed.blank, now - empty.get(t)!);
          }
        }
      if (strip && speed.first !== undefined && empty.size === 0) speed.strips ??= now;
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  });
}

async function open(page: Page) {
  await watch(page);
  await page.goto(link);
  await expect(page.locator('.dk-stage .dk-slide svg').first()).toBeVisible();
  await expect(page.locator('.dk-thumb')).toHaveCount(SLIDES);
  // What opening still does in the background is over.
  await page.waitForTimeout(1500);
}

const reset = (page: Page) => page.evaluate(() => window.speed.reset());
const said = (what: string, ms: number[]) =>
  console.log(`${what}: ${ms.map((t) => Math.round(t)).join(', ')} ms`);
/** The middle one, so that a pause of the machine itself does not fail the test. */
const middle = (ms: number[]) => [...ms].sort((a, b) => a - b)[Math.floor(ms.length / 2)]!;

test('the first slide shows within three seconds, and then within one', async ({ page }) => {
  await watch(page);
  const took: number[] = [];
  const strips: number[] = [];
  for (let i = 0; i < 4; i += 1) {
    await page.goto('about:blank');
    await page.goto(link);
    await page.waitForFunction(() => window.speed.strips !== undefined);
    took.push(await page.evaluate(() => window.speed.first!));
    strips.push(await page.evaluate(() => window.speed.strips!));
  }
  said('first slide', took);
  said('the filmstrip beside it', strips);
  expect(middle(strips)).toBeLessThan(1000 * ROOM);
  expect(took[0]).toBeLessThan(3000 * ROOM);
  expect(middle(took.slice(1))).toBeLessThan(1000 * ROOM);
});

test('another slide shows within a tenth of a second', async ({ page }) => {
  await open(page);
  const took: number[] = [];
  await page.locator('.dk-thumb').first().click();
  for (let i = 1; i <= 12; i += 1) {
    const next = page.evaluate((n) => {
      const id = document.querySelectorAll('.dk-thumb .dk-slide')[n]!.getAttribute('data-slide');
      return window.speed.until(
        () =>
          document.querySelector('.dk-stage .dk-slide')?.getAttribute('data-slide') === id &&
          !!document.querySelector('.dk-stage .dk-slide svg'),
      );
    }, i);
    await page.keyboard.press('ArrowDown');
    took.push(await next);
    await page.waitForTimeout(100);
  }
  said('change slide', took);
  expect(middle(took)).toBeLessThan(100 * ROOM);
});

test('what is pressed is picked within a tenth of a second', async ({ page }) => {
  await open(page);
  const took: number[] = [];
  for (const word of ['Milestones', 'Decisions', 'Risks', 'Milestones', 'Decisions']) {
    const at = (await page
      .locator('.dk-stage text', { hasText: new RegExp(word, 'i') })
      .first()
      .boundingBox())!;
    const next = page.evaluate(() =>
      window.speed.until(() => !!document.querySelector('.dk-stage .dk-selection')),
    );
    await page.mouse.click(at.x + 5, at.y + at.height / 2);
    took.push(await next);
    // Escape goes from a part to what holds it, and from the outermost to nothing.
    for (let i = 0; i < 6; i += 1) await page.keyboard.press('Escape');
    await expect(page.locator('.dk-stage .dk-selection')).toHaveCount(0);
  }
  said('select', took);
  expect(middle(took)).toBeLessThan(100 * ROOM);
});

/** The page is still while the slide with the most on it is dragged about. */
async function drag(page: Page, word: RegExp, inner: boolean) {
  const at = (await page.locator('.dk-stage text', { hasText: word }).first().boundingBox())!;
  const [x, y] = [at.x + 5, at.y + at.height / 2];
  if (inner) await page.keyboard.down('Control');
  await page.mouse.click(x, y);
  if (inner) await page.keyboard.up('Control');
  await expect(page.locator('.dk-stage .dk-selection').first()).toBeVisible();
  await page.waitForTimeout(300);
  await page.mouse.move(x, y);
  await reset(page);
  await page.mouse.down();
  for (let i = 1; i <= 60; i += 1) await page.mouse.move(x - i * 3, y + i * 2);
  const moving = await page.evaluate(() => window.speed.gap);
  await reset(page);
  await page.mouse.up();
  await page.waitForTimeout(300);
  const dropped = await page.evaluate(() => window.speed.gap);
  await page.keyboard.press('Control+z');
  await page.waitForTimeout(300);
  return { moving, dropped };
}

test('a drag on the densest page has no pause over 50 ms', async ({ page }) => {
  await open(page);
  await page
    .locator('.dk-thumb')
    .nth(status - 1)
    .click();
  await page.waitForTimeout(300);
  const all = [];
  for (const [word, inner] of [
    [/Milestones/i, false],
    [/Hold the/, true],
    [/Risks/i, false],
  ] as const)
    all.push(await drag(page, word, inner));
  said(
    'drag',
    all.map((a) => a.moving),
  );
  said(
    'drop',
    all.map((a) => a.dropped),
  );
  expect(middle(all.map((a) => a.moving))).toBeLessThan(50 * ROOM);
  expect(middle(all.map((a) => a.dropped))).toBeLessThan(50 * ROOM);
});

test('a letter shows within 50 ms of its key', async ({ page }) => {
  await open(page);
  await page
    .locator('.dk-thumb')
    .nth(status - 1)
    .click();
  await page
    .locator('.dk-stage text', { hasText: /Hold the/ })
    .first()
    .dblclick({ force: true });
  const words = page.getByRole('textbox', { name: 'Text' });
  await expect(words).toBeFocused();
  const took: number[] = [];
  await page.keyboard.press('End');
  let typed = '';
  for (const letter of 'xylophones quickly jump over it') {
    typed += letter;
    const next = page.evaluate((so) => {
      const field = document.activeElement as HTMLElement;
      return window.speed.until(() => field.textContent!.replace(/\s/g, ' ').includes(so));
    }, typed);
    await page.keyboard.type(letter);
    took.push(await next);
    await page.waitForTimeout(40);
  }
  said('letters', took);
  expect(middle(took)).toBeLessThan(50 * ROOM);
  // Nine in ten of them, as a machine that does something else can hold one up.
  expect([...took].sort((a, b) => a - b)[Math.floor(took.length * 0.9)]).toBeLessThan(50 * ROOM);
});

test('no slide in view of the filmstrip is blank for longer than a tenth of a second', async ({
  page,
}) => {
  await watch(page);
  await page.goto(link);
  await expect(page.locator('.dk-thumb')).toHaveCount(SLIDES);
  await page.waitForFunction(() => window.speed.strips !== undefined);
  await reset(page);
  // Right away, while the others are still being drawn, at some thirty slides a second.
  const at = await page.evaluate(() => {
    const r = window.speed.strip()!.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  });
  await page.mouse.move(at.x, at.y);
  for (let i = 0; i < 100; i += 1) {
    await page.mouse.wheel(0, 100);
    await page.waitForTimeout(25);
  }
  const far = await page.evaluate(() => window.speed.strip()!.scrollTop);
  expect(far).toBeGreaterThan(5000);
  const { blank, gap } = await page.evaluate(() => window.speed);
  said('blank, longest frame', [blank, gap]);
  expect(blank).toBeLessThan(100 * ROOM);
});

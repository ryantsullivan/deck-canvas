import { expect, test, type Page } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import * as Y from 'yjs';
import { Engine } from './engine';

/** Every file of the deck with its text. */
function files(engine: Engine): Record<string, string> {
  const folder = join(engine.root, 'sample.deck');
  const all = readdirSync(folder, { recursive: true, withFileTypes: true });
  return Object.fromEntries(
    all
      .filter((entry) => entry.isFile())
      .map((entry) => join(entry.parentPath, entry.name))
      .map((path) => [path.slice(folder.length + 1), readFileSync(path, 'utf8')]),
  );
}

const drawn = (page: Page) => page.locator('.dk-thumb').allInnerTexts();

/** Type over the title on the stage, so that the page has a history of its own. */
async function retitle(page: Page, engine: Engine, text: string) {
  await page.locator('.dk-stage g[data-id]').first().dblclick({ force: true });
  await page.getByRole('textbox', { name: 'Text' }).fill(text);
  await page.keyboard.press('Enter');
  await expect
    .poll(() => Object.values(files(engine)).some((file) => file.includes(text)))
    .toBe(true);
  await expect(page.locator('.dc-connection')).toHaveText('Saved');
}

async function open(page: Page, engine: Engine) {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  await expect(page.locator('.dc-connection')).toHaveText('Saved');
}

for (const end of ['stop', 'crash'] as const) {
  test(`a page left open after a ${end} changes nothing in the next sessions`, async ({ page }) => {
    let engine = await Engine.start();
    try {
      await open(page, engine);
      await retitle(page, engine, 'Written in the first session');
      const before = files(engine);
      const seen = await drawn(page);
      for (let round = 0; round < 2; round++) {
        if (end === 'crash') engine.crash();
        else await engine.end();
        await expect(page.locator('.dc-connection')).toHaveText('Offline');
        engine = await Engine.in(engine.root);
        await expect(page.locator('.dc-connection')).toHaveText('Saved', { timeout: 15_000 });
        // Longer than the engine waits before it saves a change.
        await page.waitForTimeout(1500);
        expect(files(engine)).toEqual(before);
        expect(await drawn(page)).toEqual(seen);
      }
      // One more edit saves the deck, with that edit and nothing else.
      await retitle(page, engine, 'Written in the last session');
      const after = files(engine);
      expect(Object.keys(after)).toEqual(Object.keys(before));
      expect(Object.keys(after).filter((f) => after[f] !== before[f])).toHaveLength(1);
    } finally {
      await engine.stop();
    }
  });
}

test('a page goes over to a session that was running already and changes nothing', async ({
  page,
}) => {
  const first = await Engine.start();
  const second = await Engine.in(first.root);
  try {
    await open(page, first);
    await retitle(page, first, 'Written in the first session');
    // The second session has the deck open too, in a document of its own.
    await second.tool('read_deck', { path: 'sample.deck' });
    const before = files(first);
    const seen = await drawn(page);
    await first.end();
    await expect(page.locator('.dc-connection')).toHaveText('Offline');
    // It takes over the first one's port, so the page finds it by itself.
    await expect(page.locator('.dc-connection')).toHaveText('Saved', { timeout: 20_000 });
    await page.waitForTimeout(1500);
    expect(files(second)).toEqual(before);
    expect(await drawn(page)).toEqual(seen);
    await retitle(page, second, 'Written in the second session');
    const after = files(second);
    expect(Object.keys(after).filter((f) => after[f] !== before[f])).toHaveLength(1);
  } finally {
    await second.stop();
  }
});

test('what a page heard before its connection broke never reaches the next session', async ({
  page,
}) => {
  const engine = await Engine.start();
  try {
    const { link, slides } = await engine.tool<{ link: string; slides: { id: string }[] }>(
      'open_deck',
      { path: 'sample.deck' },
    );
    const before = files(engine);
    // An older version of the first slide, from someone whose changes win over the engine's.
    const old = new Y.Doc();
    old.clientID = 2 ** 32 - 1;
    const id = slides[0]!.id;
    const { slide } = await engine.tool('read_slide', { path: 'sample.deck', slide: id });
    const text = JSON.stringify(slide);
    const title = /"text":"[^"]*"/;
    expect(text).toMatch(title);
    old.getMap('slides').set(id, text.replace(title, '"text":"From an earlier session"'));
    const update = [...Y.encodeStateAsUpdate(old)];
    const size: number[] = [];
    for (let n = update.length; ; n >>= 7) {
      size.push(n > 127 ? (n & 127) | 128 : n);
      if (n <= 127) break;
    }
    // The first connections hear of that change and break before they have the deck.
    const breaks = 4;
    const asked: number[] = [];
    await page.routeWebSocket(/\/ws\?doc=deck/, (socket) => {
      asked.push(Date.now());
      if (asked.length > breaks) return void socket.connectToServer();
      socket.onMessage(() => {
        socket.send(Buffer.from([0, 2, ...size, ...update]));
        setTimeout(() => void socket.close({ code: 1001 }), 100);
      });
    });
    await page.goto(link);
    await expect(page.locator('.dc-connection')).toHaveText('Saved', { timeout: 15_000 });
    // Each time it waits longer before it asks again: 200, 400, 800 and 1600 ms.
    expect(asked).toHaveLength(breaks + 1);
    expect(asked[breaks]! - asked[breaks - 1]!).toBeGreaterThan(1500);
    await page.waitForTimeout(1500);
    await expect(page.getByText('From an earlier session')).toHaveCount(0);
    expect(files(engine)).toEqual(before);
  } finally {
    await engine.stop();
  }
});

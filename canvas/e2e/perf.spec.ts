import { expect, test } from '@playwright/test';
import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';
import { slideFile } from './files';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('a deck of 30 slides opens in under a second', async ({ page }) => {
  // The sample's charts, diagram and text, over and over.
  const folder = join(engine.root, 'sample.deck');
  const file = join(folder, 'deck.json');
  const deck = JSON.parse(readFileSync(file, 'utf8')) as { slides: string[] };
  const own = [...deck.slides];
  for (let i = own.length; i < 30; i += 1) {
    const from = own[i % own.length]!;
    const id = `${from}-${i}`;
    copyFileSync(slideFile(engine.root, from), slideFile(engine.root, id));
    deck.slides.push(id);
  }
  writeFileSync(file, JSON.stringify(deck));
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });

  // The best of three, so that another test busy at the same moment does not count.
  const took: number[] = [];
  for (let i = 0; i < 3; i += 1) {
    await page.goto('about:blank');
    await page.addInitScript(() => {
      const look = () => {
        const thumbs = [...document.querySelectorAll('.dk-thumb')];
        const drawn = document.querySelector('.dk-stage .dk-slide svg');
        if (thumbs.length === 30 && drawn && thumbs.every((t) => t.querySelector('svg')))
          Object.assign(window, { opened: performance.now() });
        else requestAnimationFrame(look);
      };
      look();
    });
    await page.goto(link);
    const opened = await page.waitForFunction(() => (window as { opened?: number }).opened);
    took.push((await opened.jsonValue())!);
  }
  console.log(`30 slides opened in ${took.map((t) => Math.round(t)).join(', ')} ms`);
  expect(Math.min(...took)).toBeLessThan(1000);
});

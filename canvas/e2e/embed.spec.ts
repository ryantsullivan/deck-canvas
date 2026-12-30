import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

test('a live block is drawn on the page and follows its source', async ({ page }) => {
  // The block is a slide of another deck, asked for the way any canvas asks for any other.
  const source = await engine.tool<{ slides: { id: string }[] }>('new_deck', {
    path: 'plan.deck',
    title: 'Plan as it was',
  });
  const view = source.slides[0]!.id;
  const opened = await engine.tool<{ link: string; slides: { id: string }[] }>('open_deck', {
    path: 'sample.deck',
  });
  const frame = { x: 7, y: 3, w: 4, h: 2.25 };
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: opened.slides[0]!.id,
    mode: 'direct',
    set: [
      { id: 'e-block', type: 'embed', kind: 'deck', src: 'plan.deck', view, box: frame },
      {
        id: 'e-gone',
        type: 'embed',
        kind: 'deck',
        src: 'later.deck',
        box: { ...frame, x: 1 },
      },
    ],
  });
  await page.goto(opened.link);
  const stage = page.locator('.dk-stage');
  const block = stage.locator('g[data-id="e-block"]');
  await expect(block).toContainText('Plan as it was');
  await expect(page.locator('.dk-thumb').first()).toContainText('Plan as it was');

  // Its source changes: the block follows on both, and the deck around it is left alone.
  await engine.tool('set_storyline', {
    path: 'plan.deck',
    slides: [{ id: view, title: 'Plan as it is now' }],
  });
  await expect(block).toContainText('Plan as it is now');
  await expect(page.locator('.dk-thumb').first()).toContainText('Plan as it is now');

  // So does a file its source reads: a chart in the block follows its CSV.
  const data = join(engine.root, 'plan.deck/data');
  mkdirSync(data);
  writeFileSync(join(data, 'hours.csv'), 'Quarter,Hours\nSpring,9\nSummer,6\n');
  await engine.tool('edit_slide', {
    path: 'plan.deck',
    slide: view,
    mode: 'direct',
    set: [
      {
        id: 'e-chart',
        type: 'chart',
        chart: 'column',
        data: { csv: 'data/hours.csv' },
        box: { x: 2, y: 4, w: 8, h: 3 },
      },
    ],
  });
  await expect(block).toContainText('Summer');
  writeFileSync(join(data, 'hours.csv'), 'Quarter,Hours\nSpring,9\nAutumn,6\n');
  await expect(block).toContainText('Autumn', { timeout: 10_000 });

  // A block whose file is not there says so quietly, and is drawn once the file is.
  const gone = stage.locator('g[data-id="e-gone"]');
  await expect(gone).toContainText('later.deck');
  await engine.tool('new_deck', { path: 'later.deck', title: 'Here at last' });
  await expect(gone).toContainText('Here at last', { timeout: 10_000 });
});

import { expect, test } from '@playwright/test';
import { Engine } from './engine';

let engine: Engine;
test.beforeEach(async () => {
  engine = await Engine.start();
});
test.afterEach(() => engine.stop());

test('each slide lands in the filmstrip as Claude builds it', async ({ page }) => {
  const path = 'plan.deck';
  const { link } = await engine.tool<{ link: string }>('new_deck', { path, title: 'Pilot plan' });
  await page.goto(link);
  const thumbs = page.locator('.dk-thumb');
  await expect(thumbs).toHaveCount(1);

  // The storyline first: every slide is there with its title, still to be built.
  const titles = ['Claims wait nine days', 'Intake can be automated', 'We ask for a pilot'];
  const read = () => engine.tool<{ slides: { id: string }[] }>('read_deck', { path });
  const first = (await read()).slides[0]!.id;
  await engine.tool('set_storyline', {
    path,
    slides: titles.map((title, i) => (i === 0 ? { id: first, title } : { title })),
  });
  const { slides } = await read();
  await expect(thumbs).toHaveCount(titles.length);
  for (const [i, title] of titles.entries()) await expect(thumbs.nth(i)).toContainText(title);

  // Then one after another, each shown while the rest are still to come.
  for (const [i, { id }] of slides.entries()) {
    await engine.tool('build_slide', {
      path,
      slide: id,
      layout: 'exhibit',
      mode: 'direct',
      elements: [
        { id: 'e-title', zone: 'title', type: 'text', text: titles[i] },
        { id: 'e-main', zone: 'main', type: 'text', text: `- Point ${i + 1}` },
      ],
    });
    await expect(thumbs.nth(i)).toContainText(`Point ${i + 1}`);
    await expect(thumbs.filter({ hasText: 'Point' })).toHaveCount(i + 1);
  }
});

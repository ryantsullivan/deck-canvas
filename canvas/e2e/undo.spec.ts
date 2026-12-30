import { expect, test } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import * as Y from 'yjs';
import { person, removeElements } from '../src/edit';
import { History, mergeIds } from '../src/history';
import { addSlide, moveSlides, removeSlides } from '../src/slides';
import { Engine } from './engine';

let engine: Engine;
test.beforeAll(async () => {
  engine = await Engine.start();
});
test.afterAll(() => engine.stop());

interface Read {
  slide: { elements: { id: string; zone?: string; text?: string; box?: { x: number } }[] };
}

test('the person undoes and redoes their own edits, and never Claude’s', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await engine.tool('set_mode', { path: 'sample.deck', mode: 'direct' });
  const slide = () => engine.tool<Read>('read_slide', { path: 'sample.deck', slide: 1 });
  const title = (await slide()).slide.elements.find((e) => e.zone === 'title')!;
  const find = async () => (await slide()).slide.elements.find((e) => e.id === title.id);
  await page.goto(link);
  const drawn = page.locator(`.dk-stage g[data-id="${title.id}"]`).first();
  await drawn.click({ force: true });
  await expect(page.locator('.dk-selection')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();

  // With nothing left to undo, the button turns off and the slide has the keys again.
  await page.keyboard.press('ArrowRight');
  const undo = page.getByRole('button', { name: 'Undo', exact: true });
  await undo.click();
  await expect(undo).toBeDisabled();
  await expect(page.locator('.dk-catch')).toBeFocused();
  await expect(page.locator('.dk-selection')).toHaveCount(1);

  // Four quick nudges are one step; a retype is another.
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
  await expect.poll(async () => !!(await find())?.box).toBe(true);
  await drawn.dblclick({ force: true });
  const field = page.getByRole('textbox', { name: 'Text' });
  await field.fill('Claims, twice as fast');
  await field.press('Enter');
  await expect.poll(async () => (await find())?.text).toBe('Claims, twice as fast');

  // Claude changes another slide meanwhile.
  const second = await engine.tool<Read>('read_slide', { path: 'sample.deck', slide: 2 });
  const other = second.slide.elements.find((e) => e.zone === 'title')!;
  await engine.tool('edit_slide', {
    path: 'sample.deck',
    slide: 2,
    set: [{ ...other, text: 'Claude was here' }],
  });

  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await find())?.text).toBe(title.text);
  expect((await find())?.box).toBeTruthy();
  await page.keyboard.press('Control+z');
  await expect.poll(async () => (await find())?.zone).toBe('title');
  expect((await find())?.box).toBeUndefined();
  await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
  const after = await engine.tool<Read>('read_slide', { path: 'sample.deck', slide: 2 });
  expect(after.slide.elements.find((e) => e.id === other.id)?.text).toBe('Claude was here');

  await page.keyboard.press('Control+Shift+z');
  await expect.poll(async () => !!(await find())?.box).toBe(true);
  await page.getByRole('button', { name: 'Redo', exact: true }).click();
  await expect.poll(async () => (await find())?.text).toBe('Claims, twice as fast');
});

function deck(slides: string[]): { doc: Y.Doc; history: History } {
  const doc = new Y.Doc();
  doc.getMap('deck').set('json', JSON.stringify({ title: 'D', slides, review: 'approved' }));
  for (const id of slides)
    doc.getMap('slides').set(id, JSON.stringify({ id, layout: 'blank', elements: [] }));
  const history = new History(
    () => {},
    async (drawings) => drawings.map((d) => d.module),
  );
  history.attach(doc);
  return { doc, history };
}
const json = (doc: Y.Doc) =>
  JSON.parse(doc.getMap('deck').get('json') as string) as Record<string, unknown>;

test('undoing a new slide opens the slide it came from', async ({ page }) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.goto(link);
  const thumbs = page.locator('.dk-filmstrip .dk-thumb');
  await thumbs.nth(4).click();
  await page.keyboard.press('Alt+n');
  await expect(thumbs).toHaveCount(8);
  await expect(thumbs.nth(5)).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Control+z');
  await expect(thumbs).toHaveCount(7);
  await expect(thumbs.nth(4)).toHaveAttribute('aria-current', 'true');
});

test('undo keeps what others did to the deck since', () => {
  const { doc, history } = deck(['a', 'b', 'c']);
  moveSlides(doc, ['a'], 'c');
  expect(json(doc)).toMatchObject({ slides: ['b', 'c', 'a'], review: 'inReview' });
  // Someone else renames the deck and adds a slide.
  doc.getMap('slides').set('x', JSON.stringify({ id: 'x', layout: 'blank', elements: [] }));
  doc
    .getMap('deck')
    .set('json', JSON.stringify({ ...json(doc), title: 'New', slides: ['b', 'x', 'c', 'a'] }));
  expect(history.undo()).toBe('all');
  // The order comes back around the new slide, the name stays, and so does the review state.
  expect(json(doc)).toEqual({ title: 'New', slides: ['a', 'x', 'b', 'c'], review: 'inReview' });
  expect(history.redo()).toBe('all');
  expect(json(doc).slides).toEqual(['b', 'x', 'c', 'a']);
});

test('undoing a new slide leaves it when someone has worked on it', () => {
  const { doc, history } = deck(['a', 'b']);
  const id = addSlide(doc, 'a');
  doc.getMap('elements').set(`${id}/e-title`, JSON.stringify({ id: 'e-title', text: 'Theirs' }));
  expect(history.undo()).toBe('refused');
  expect(json(doc).slides).toEqual(['a', id, 'b']);
  expect(history.canRedo).toBe(false);

  // A slide nobody else touched goes, and a removed one comes back whole, in its place.
  addSlide(doc, null);
  expect(history.undo()).toBe('all');
  expect(json(doc).slides).toEqual(['a', id, 'b']);
  removeSlides(doc, [id]);
  expect(doc.getMap('elements').size).toBe(0);
  expect(history.undo()).toBe('all');
  expect(json(doc).slides).toEqual(['a', id, 'b']);
  expect(doc.getMap('elements').size).toBe(2);
});

test('slides Claude suggests keep their place when slides before them come and go', () => {
  const { doc, history } = deck(['a', 'b', 'c']);
  const suggested = {
    id: 'g',
    author: { kind: 'claude', name: 'Claude' },
    kind: 'slide',
    slide: 'n',
    at: 2,
    after: { id: 'n', layout: 'blank', elements: [] },
  };
  doc.getMap('suggestions').set('g', JSON.stringify(suggested));
  const at = () =>
    (JSON.parse(doc.getMap('suggestions').get('g') as string) as typeof suggested).at;
  addSlide(doc, 'a');
  expect(at()).toBe(3);
  removeSlides(doc, ['a']);
  expect(at()).toBe(2);
  removeSlides(doc, ['c']);
  expect(at()).toBe(2);
  history.undo();
  history.undo();
  expect(at()).toBe(3);
  // One suggested since then moves with them too.
  const later = { ...suggested, id: 'h', slide: 'm', at: 3 };
  doc.getMap('suggestions').set('h', JSON.stringify(later));
  history.redo();
  expect((JSON.parse(doc.getMap('suggestions').get('h') as string) as typeof later).at).toBe(2);
  history.undo();
  // Claude puts a slide in before it, then the person takes their first one back.
  doc.getMap('suggestions').set('g', JSON.stringify({ ...suggested, at: 4 }));
  history.undo();
  expect(at()).toBe(3);
});

test('an element of a slide that is gone does not come back alone', () => {
  const { doc, history } = deck(['a']);
  person(doc, () => doc.getMap('elements').set('a/e', '{"id":"e"}'));
  person(doc, () => doc.getMap('elements').delete('a/e'));
  doc.getMap('slides').delete('a');
  expect(history.undo()).toBe('some');
  expect(doc.getMap('elements').size).toBe(0);
});

test('undoing sends an approved deck back to review, and keeps notes and edits made since', () => {
  const { doc, history } = deck(['a']);
  const set = (text: string, by: string) =>
    doc.transact(() => doc.getMap('elements').set('a/e', JSON.stringify({ id: 'e', text })), by);
  set('One', 'claude');
  person(doc, () => doc.getMap('elements').set('a/e', '{"id":"e","text":"Two"}'));
  doc.getMap('deck').set('json', JSON.stringify({ ...json(doc), review: 'approved' }));
  expect(history.undo()).toBe('all');
  expect(json(doc).review).toBe('inReview');

  // Two quick nudges with someone else's edit between them are two steps.
  const nudge = (x: number) =>
    person(
      doc,
      () => {
        const e = JSON.parse(doc.getMap('elements').get('a/e') as string) as object;
        doc.getMap('elements').set('a/e', JSON.stringify({ ...e, x }));
      },
      'nudge',
    );
  nudge(1);
  set('Theirs', 'claude');
  nudge(2);
  expect(history.undo()).toBe('all');
  expect(doc.getMap('elements').get('a/e')).toContain('Theirs');
  expect(history.undo()).toBe('some');
  expect(doc.getMap('elements').get('a/e')).toContain('Theirs');

  // Bringing back a suggestion the person turned down changes nothing on the slides.
  doc.getMap('deck').set('json', JSON.stringify({ ...json(doc), review: 'approved' }));
  doc.getMap('suggestions').set('g', '{"id":"g"}');
  doc.transact(() => doc.getMap('suggestions').delete('g'), 'person');
  expect(history.undo()).toBe('all');
  expect(doc.getMap('suggestions').has('g')).toBe(true);
  expect(json(doc).review).toBe('approved');

  // Notes written on a new slide keep it.
  const id = addSlide(doc, 'a');
  doc.getMap('notes').set(id, 'Say this first.');
  expect(history.undo()).toBe('refused');
  expect(json(doc).slides).toEqual(['a', id]);
});

test('an element someone has worked on since keeps its place in the slide', () => {
  const { doc, history } = deck(['a']);
  const list = () =>
    (JSON.parse(doc.getMap('slides').get('a') as string) as { elements: string[] }).elements;
  doc
    .getMap('slides')
    .set('a', JSON.stringify({ id: 'a', layout: 'blank', elements: ['x', 'y', 'z'] }));
  for (const id of ['x', 'y', 'z'])
    doc.getMap('elements').set(`a/${id}`, JSON.stringify({ id, text: id }));
  const elements = ['x', 'y', 'z'].map((id) => ({ id, type: 'text', text: id }));
  removeElements(doc, { id: 'a', layout: 'blank', elements }, ['x', 'y']);
  expect(history.undo()).toBe('all');
  expect(list()).toEqual(['x', 'y', 'z']);
  doc.getMap('elements').set('a/x', JSON.stringify({ id: 'x', text: 'Theirs' }));
  expect(history.redo()).toBe('some');
  expect(list()).toEqual(['x', 'z']);
  expect(doc.getMap('elements').get('a/x')).toContain('Theirs');
});

test('list changes merge item by item', () => {
  expect(mergeIds(['a', 'b'], ['a'], ['b', 'c', 'a']).ids).toEqual(['c', 'a']);
  expect(mergeIds(['a', 'c'], ['a', 'b', 'c'], ['c', 'x', 'a'])).toEqual({
    ids: ['c', 'x', 'a', 'b'],
    whole: true,
  });
  // Someone reordered since: their order stands.
  expect(mergeIds(['a', 'b', 'c'], ['b', 'a', 'c'], ['c', 'b', 'a'])).toEqual({
    ids: ['c', 'b', 'a'],
    whole: false,
  });
  expect(mergeIds(['a', 'b', 'c'], ['b', 'c', 'a'], ['c', 'b', 'a'])).toEqual({
    ids: ['c', 'b', 'a'],
    whole: false,
  });
});

test('a group someone has worked on since is not taken half apart', () => {
  const { doc, history } = deck(['a']);
  const elements = doc.getMap('elements');
  elements.set('a/x', '{"id":"x"}');
  const group = () =>
    person(
      doc,
      () => {
        elements.delete('a/x');
        elements.set('a/g', '{"id":"g","children":[{"id":"x"}]}');
      },
      undefined,
      true,
    );
  group();
  elements.set('a/g', '{"id":"g","children":[{"id":"x","text":"Theirs"}]}');
  expect(history.undo()).toBe('refused');
  expect(elements.has('a/x')).toBe(false);

  elements.delete('a/g');
  elements.set('a/x', '{"id":"x"}');
  group();
  expect(history.undo()).toBe('all');
  expect(elements.has('a/g')).toBe(false);
  expect(history.redo()).toBe('all');
  expect(elements.has('a/x')).toBe(false);
});

test('each change of Claude’s undoes in one step, drawings too', async ({ page }) => {
  const own = await Engine.start();
  try {
    const path = 'sample.deck';
    const { link } = await own.tool<{ link: string }>('open_deck', { path });
    await own.tool('set_mode', { path, mode: 'direct' });
    await page.goto(link);
    const claude = page.getByRole('button', { name: /^AI/ });
    const last = page.getByRole('menuitem', { name: 'Undo the AI’s last change' });
    const flow = join(own.root, path, 'diagrams/claim-flow.jsx');
    const before = readFileSync(flow, 'utf8');

    // A move of the diagram, one call that retitles every slide, then one that redraws a diagram.
    await own.tool('edit_slide', {
      path,
      slide: 's-flow',
      set: [
        {
          id: 'e-flow',
          type: 'diagram',
          module: 'claim-flow',
          box: { x: 1, y: 2.5, w: 10, h: 4 },
        },
      ],
    });
    await own.tool('set_storyline', {
      path,
      thought: 'Automate intake first',
      slides: (await own.tool<{ slides: { id: string }[] }>('read_deck', { path })).slides.map(
        ({ id }, i) => ({ id, title: `Point ${i + 1}` }),
      ),
    });
    await own.tool('edit_drawing', {
      path,
      slide: 's-flow',
      element: 'e-flow',
      labels: [{ id: 'assess-days', text: 'One day' }],
    });
    const thumbs = page.locator('.dk-thumb');
    await expect(thumbs.nth(5)).toContainText('One day');

    // Something else of the person's in between stays.
    await page.locator('.dk-stage g[data-id="e-title"]').first().click({ force: true });
    await page.keyboard.press('ArrowRight');
    await claude.click();
    await last.click();
    await expect(thumbs.nth(5)).toContainText('Two days');
    await expect(thumbs.nth(5)).toHaveAttribute('aria-current', 'true');
    expect(readFileSync(flow, 'utf8')).toBe(before);
    await expect(thumbs.nth(5)).toContainText('Point 6');

    // The person's own undo brings Claude's change back.
    await page.locator('.dk-editor').focus();
    await page.keyboard.press('Control+z');
    await expect(thumbs.nth(5)).toContainText('One day');
    await page.keyboard.press('Control+Shift+z');
    await expect(thumbs.nth(5)).toContainText('Two days');

    await page.keyboard.press('Alt+z');
    await expect(thumbs.nth(1)).toContainText('Claims wait nine days');
    await expect(thumbs.nth(6)).not.toContainText('Point 7');
    const { thought } = await own.tool<{ thought?: string }>('read_deck', { path });
    expect(thought ?? null).not.toBe('Automate intake first');

    // The move too, though the diagram has been redrawn and back since; then nothing is left.
    await claude.click();
    await last.click();
    const place = async () =>
      (
        await own.tool<{ slide: { elements: { id: string; zone?: string }[] } }>('read_slide', {
          path,
          slide: 's-flow',
        })
      ).slide.elements.find((e) => e.id === 'e-flow')?.zone;
    await expect.poll(place).toBe('main');
    await claude.click();
    await expect(last).toHaveAttribute('aria-disabled', 'true');
  } finally {
    await own.stop();
  }
});

test('undoing a redraw leaves a copy of the slide as it is', async ({ page }) => {
  const own = await Engine.start();
  try {
    const path = 'sample.deck';
    const { link } = await own.tool<{ link: string }>('open_deck', { path });
    await own.tool('set_mode', { path, mode: 'direct' });
    await page.goto(link);
    for (const text of ['Three days', 'One day'])
      await own.tool('edit_drawing', {
        path,
        slide: 's-flow',
        element: 'e-flow',
        labels: [{ id: 'assess-days', text }],
      });
    const thumbs = page.locator('.dk-thumb');
    await expect(thumbs.nth(5)).toContainText('One day');
    await thumbs.nth(5).click();
    await page.keyboard.press('Control+d');
    await expect(thumbs).toHaveCount(8);
    await page.keyboard.press('Alt+z');
    await expect(thumbs.nth(5)).toContainText('Three days');
    // Both redraws, though the diagram has a drawing of its own since the first undo.
    await page.keyboard.press('Alt+z');
    await expect(thumbs.nth(5)).toContainText('Two days');
    await expect(thumbs.nth(6)).toContainText('One day');
    for (const text of ['Three days', 'One day']) {
      await page.keyboard.press('Control+z');
      await expect(thumbs.nth(5)).toContainText(text);
    }
    // Pressed twice at once, it takes back two.
    for (const text of ['Four days', 'Five days'])
      await own.tool('edit_drawing', {
        path,
        slide: 's-flow',
        element: 'e-flow',
        labels: [{ id: 'assess-days', text }],
      });
    await expect(thumbs.nth(5)).toContainText('Five days');
    await page.keyboard.press('Alt+z');
    await page.keyboard.press('Alt+z');
    await expect(thumbs.nth(5)).toContainText('One day');
  } finally {
    await own.stop();
  }
});

test('a grouping of Claude’s goes back whole or not at all', async () => {
  const { doc, history } = deck(['a']);
  const elements = doc.getMap('elements');
  const [x, y] = ['x', 'y'].map((id) => ({ id, type: 'text', text: id }));
  const group = { id: 'g', type: 'group', children: [x, y] };
  const change = (key: string, before?: object, after?: object) => ({
    map: 'elements' as const,
    key: `a/${key}`,
    before: before && JSON.stringify(before),
    after: after && JSON.stringify(after),
  });
  const changes = [change('x', x), change('y', y), change('g', undefined, group)];
  elements.set('a/g', JSON.stringify({ ...group, name: 'Moved' }));
  expect(await history.takeBack(changes)).toBe('refused');
  expect([...elements.keys()]).toEqual(['a/g']);
  elements.set('a/g', JSON.stringify(group));
  expect(await history.takeBack(changes)).toBe('all');
  expect([...elements.keys()].sort()).toEqual(['a/x', 'a/y']);
  // The person's undo of that is whole too.
  elements.set('a/x', JSON.stringify({ ...x, text: 'Edited since' }));
  expect(await history.undo()).toBe('refused');
  expect([...elements.keys()].sort()).toEqual(['a/x', 'a/y']);
});

test('a diagram changed while its drawing comes back keeps its earlier steps', async () => {
  const doc = new Y.Doc();
  doc.getMap('deck').set('json', JSON.stringify({ title: 'D', slides: ['a'] }));
  doc.getMap('slides').set('a', JSON.stringify({ id: 'a', layout: 'blank', elements: ['f'] }));
  const elements = doc.getMap<string>('elements');
  const drawn = (rev: string, more = {}) =>
    JSON.stringify({ id: 'f', type: 'diagram', module: 'flow', rev, ...more });
  elements.set('a/f', drawn('2'));
  const told: unknown[] = [];
  let meanwhile = () => {};
  const history = new History(
    () => {},
    async (drawings) => {
      meanwhile();
      return drawings.map(() => 'flow-own');
    },
    async (moved) => void told.push(...moved),
  );
  history.attach(doc);
  const step = (before: string, after: string) => [
    { map: 'elements' as const, key: 'a/f', before: drawn(before), after: drawn(after) },
  ];
  // Someone moves the diagram before its earlier drawing is back, so it stays as it is.
  meanwhile = () => elements.set('a/f', drawn('2', { hidden: true }));
  expect(await history.takeBack(step('1', '2'))).toBe('some');
  expect(told).toEqual([]);
  elements.set('a/f', drawn('2'));
  meanwhile = () => {};
  expect(await history.takeBack(step('1', '2'))).toBe('all');
  expect(told).toEqual([{ slide: 'a', element: 'f', from: 'flow', to: 'flow-own' }]);
});

test('a redo pressed while its undo is still going waits for it', async () => {
  const { history } = deck(['a']);
  const did: string[] = [];
  let settle = (_: 'all' | 'failed') => {};
  const slow = (what: string) => () => {
    did.push(what);
    return new Promise<'all' | 'failed'>((go) => (settle = go));
  };
  history.did({ undo: slow('undo'), redo: slow('redo') });
  const undone = history.undo();
  expect([history.canUndo, history.canRedo]).toEqual([false, true]);
  const redone = history.redo();
  expect(did).toEqual(['undo']);
  settle('all');
  expect(await undone).toBe('all');
  await expect.poll(() => did).toEqual(['undo', 'redo']);
  settle('all');
  expect(await redone).toBe('all');
  expect([history.canUndo, history.canRedo]).toEqual([true, false]);

  // Undo, redo, undo, each pressed before the last is done.
  did.length = 0;
  const three = [history.undo()];
  expect([history.canUndo, history.canRedo]).toEqual([false, true]);
  three.push(history.redo());
  expect([history.canUndo, history.canRedo]).toEqual([true, false]);
  three.push(history.undo());
  expect([history.canUndo, history.canRedo]).toEqual([false, true]);
  for (const n of [1, 2, 3]) {
    await expect.poll(() => did.length).toBe(n);
    settle('all');
  }
  expect(await Promise.all(three)).toEqual(['all', 'all', 'all']);
  expect(did).toEqual(['undo', 'redo', 'undo']);
  expect([history.canUndo, history.canRedo]).toEqual([false, true]);
  const back = history.redo();
  settle('all');
  await back;

  // An undo that failed left nothing to redo, and stays to be tried again.
  const failed = history.undo();
  const nothing = history.redo();
  settle('failed');
  expect([await failed, await nothing]).toEqual(['failed', 'failed']);
  expect([history.canUndo, history.canRedo]).toEqual([true, false]);
});

test('a connection that drops while a drawing comes back loses no step', async () => {
  const { doc } = deck(['a']);
  const drawn = (rev: string) => JSON.stringify({ id: 'f', type: 'diagram', module: 'flow', rev });
  doc.getMap('elements').set('a/f', drawn('2'));
  const asked: string[] = [];
  const cut = new History(
    () => {},
    async (drawings) => {
      asked.push(...drawings.map((d) => `${d.from} to ${d.to}`));
      if (asked.length === 1) cut.attach(new Y.Doc());
      return drawings.map((d) => d.module);
    },
  );
  cut.attach(doc);
  const change = { map: 'elements' as const, key: 'a/f', before: drawn('1'), after: drawn('2') };
  expect(await cut.takeBack([change])).toBe('failed');
  // The drawing the deck still names is back.
  expect(asked).toEqual(['2 to 1', '1 to 2']);
  // Once the deck is here again, the same step can go.
  cut.attach(doc);
  expect(await cut.takeBack([change])).toBe('all');
});

test('redo asked for while an undo is still being written waits for it', async () => {
  const { doc } = deck(['a']);
  const went: string[] = [];
  const act = (name: string) => async () => {
    await new Promise((done) => setTimeout(done, 20));
    went.push(name);
    return 'all' as const;
  };
  const seen: boolean[] = [];
  const history: History = new History(
    () => seen.push(history.canRedo),
    async (drawings) => drawings.map((d) => d.module),
  );
  history.attach(doc);
  history.did({ undo: act('undo'), redo: act('redo') });
  const undone = history.undo();
  expect(history.canRedo).toBe(true);
  expect(seen.at(-1)).toBe(true);
  const redone = history.redo();
  expect([await undone, await redone]).toEqual(['all', 'all']);
  expect(went).toEqual(['undo', 'redo']);
  expect([history.canUndo, history.canRedo]).toEqual([true, false]);
});

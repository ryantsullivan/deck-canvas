import { cpSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { expect, test } from '@playwright/test';
import { asksAi } from '../../vendor/canvas-design/src/ai';
import { Engine } from './engine';

// Decks made when the canvas still called it Claude: their files say so, and people see AI.

let engine: Engine;
let slide: string;
test.beforeAll(async () => {
  const root = mkdtempSync(join(tmpdir(), 'deck-e2e-'));
  const deck = join(root, 'sample.deck');
  cpSync(resolve(import.meta.dirname, '../../examples/sample.deck'), deck, { recursive: true });
  slide = (JSON.parse(readFileSync(join(deck, 'deck.json'), 'utf8')) as { slides: string[] })
    .slides[0]!;
  const said = (id: string, kind: string, name: string, body: string) => ({
    id,
    author: { kind, name },
    body,
    createdAt: '2026-12-21T10:00:00Z',
  });
  const threads = [
    [said('c-1', 'person', 'Pat', '@claude is this right?')],
    [
      said('c-2', 'person', 'Pat', '@claude shorten this'),
      said('c-3', 'claude', 'Claude', 'It is one line now.'),
    ],
  ].map((comments, i) => ({ id: `t-${i + 1}`, anchor: { slide }, comments }));
  writeFileSync(join(deck, 'comments.json'), JSON.stringify({ version: 1, threads }));
  engine = await Engine.in(root);
});
test.afterAll(() => engine.stop());

test('comments of an older deck still reach the session, and its answers are named AI', async ({
  page,
}) => {
  const { link } = await engine.tool<{ link: string }>('open_deck', { path: 'sample.deck' });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(link);
  const rail = page.getByRole('complementary', { name: 'Comments and suggestions' });
  const answered = rail.locator('.dc-thread', { hasText: 'It is one line now.' });
  await expect(answered.locator('.dc-comment-author')).toHaveText(['Pat', 'AI']);

  const waiting = async () =>
    (
      await engine.tool<{ requests: { thread: string }[] }>('get_feedback', {
        path: 'sample.deck',
      })
    ).requests.map((r) => r.thread);
  expect(await waiting()).toEqual(['t-1']);

  // A comment written now asks with @ai.
  await rail.getByRole('button', { name: 'Comment', exact: true }).click();
  await rail.getByRole('textbox', { name: 'Comment' }).fill('@ai add a source');
  await rail.getByRole('button', { name: 'Comment', exact: true }).last().click();
  await expect.poll(async () => (await waiting()).length).toBe(2);
});

test('the page and the engine agree on what asks AI', () => {
  for (const asks of ['@ai shorter', 'Shorter, @AI.', '(@ai)', '@ai', '@Claude shorter'])
    expect(asksAi(asks), asks).toBe(true);
  for (const not of [
    'Ask pat@ai.example',
    '@ai.example',
    '@aida look',
    '@ai-team look',
    'The AI',
    'email@claudecorp.example',
  ])
    expect(asksAi(not), not).toBe(false);
});

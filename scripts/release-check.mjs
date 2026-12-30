#!/usr/bin/env node
// @ts-check
/**
 * Installs an assembled plugin the way a person does and proves that the installed copy works:
 *
 *   node scripts/release-check.mjs [out/plugin]
 *
 * It adds the folder as a marketplace and installs the plugin with the Claude Code CLI under an empty
 * home folder, checks that the copy is whole and its engine runs on its own, runs the hooks, opens the
 * canvas page, makes a deck and exports it, and on Linux plays the eval solutions on the installed
 * engine. No model and no network is needed. It runs on Linux and on Windows.
 */
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import {
  accessSync,
  constants,
  existsSync,
  globSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { ENGINE, ENGINE_WINDOWS, checkTree } from './assemble-plugin.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const tree = resolve(process.argv[2] ?? join(here, '../out/plugin'));
const home = mkdtempSync(join(tmpdir(), 'deck-release-'));
const windows = process.platform === 'win32';
/** @type {Record<string, string | undefined>} */
const env = { PATH: process.env.PATH, HOME: home, CLAUDE_PROJECT_DIR: home };
if (windows) {
  // No Windows program gets far without these.
  for (const name of ['SystemRoot', 'ComSpec', 'PATHEXT', 'TEMP', 'TMP'])
    env[name] = process.env[name];
  Object.assign(env, { USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home });
}

/** @param {string[]} args */
function claude(...args) {
  // On Windows npm installs it as a script, which only a shell starts.
  execFileSync('claude', args, { env, stdio: 'inherit', shell: windows });
}

/** @param {number} ms */
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** @param {boolean} ok @param {string} what */
function expect(ok, what) {
  if (!ok) throw new Error(`Not ready to release: ${what}`);
  console.log(`✓ ${what}`);
}

try {
  const wanted = JSON.parse(readFileSync(join(tree, '.claude-plugin/plugin.json'), 'utf8')).version;
  // Apart from the copy below, so that it shows whether the install lost something.
  const missing = checkTree(tree, { requireBuilt: true });
  expect(missing.length === 0, `the plugin is whole before it is installed ${missing.join('; ')}`);
  claude('plugin', 'marketplace', 'add', tree);
  claude('plugin', 'install', 'deck-canvas@deck-canvas');
  const [manifest] = globSync('.claude/plugins/cache/**/deck-canvas/*/.claude-plugin/plugin.json', {
    cwd: home,
  });
  expect(manifest !== undefined, 'the plugin installs from a marketplace');
  const installed = join(home, manifest, '../..');
  const problems = checkTree(installed, { requireBuilt: true });
  expect(problems.length === 0, `the installed copy is whole ${problems.join('; ')}`);
  expect(
    JSON.parse(readFileSync(join(home, manifest), 'utf8')).version === wanted,
    `the installed version is ${wanted}`,
  );

  const engine = join(installed, windows ? ENGINE_WINDOWS : ENGINE);
  if (!windows) {
    accessSync(engine, constants.X_OK);
    const kind = execFileSync('file', ['-b', engine], { encoding: 'utf8' });
    expect(/static/.test(kind), 'the engine is executable and static');
  }

  const start = spawnSync(engine, ['hook', 'session-start'], {
    env,
    input: '{"session_id":"release-check"}',
    encoding: 'utf8',
  });
  expect(
    start.status === 0 && start.stdout === '',
    `the session hook finds nothing missing ${start.stdout}`,
  );

  // The hook that wakes Claude listens for a session that stays open, and not for one that prints its
  // answer and ends. It tells them apart by the words that started the process.
  for (const [words, listens] of /** @type {[string[], boolean][]} */ ([
    [['-p'], false],
    [[], true],
  ])) {
    const session = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)', 'x', ...words]);
    const hook = spawn(engine, ['hook', 'listen'], {
      env: { ...env, CLAUDE_PID: String(session.pid) },
      stdio: ['pipe', 'ignore', 'inherit'],
    });
    const ended = new Promise((done) => hook.on('exit', done));
    hook.stdin.end('{"hook_event_name":"SessionStart"}');
    const folder = join(home, '.deck-canvas/listeners');
    const heard = () => existsSync(folder) && readdirSync(folder).some((f) => f.endsWith('.json'));
    const began = (async () => {
      for (let i = 0; i < 100 && !heard(); i++) await sleep(100);
    })();
    await Promise.race([ended, began]);
    expect(heard() === listens, `it ${listens ? 'listens' : 'does not listen'} for that session`);
    session.kill();
    await Promise.race([ended, sleep(10_000)]);
    expect(hook.exitCode === 0, 'and stops when the session does');
  }

  // The engine prints its link, token and all, once the page is served.
  const running = spawn(engine, [], { env: { ...env, DECK_CANVAS_PORT: '0' } });
  try {
    const link = await new Promise((found, lost) => {
      let said = '';
      running.stderr.on('data', (chunk) => {
        said += chunk;
        const url = /http:\/\/127\.0\.0\.1:\d+\/\S*/.exec(said);
        if (url) found(url[0]);
      });
      running.on('exit', () => lost(new Error(`the engine stopped: ${said}`)));
      setTimeout(() => lost(new Error('the engine printed no link')), 10_000).unref();
    });
    const page = await fetch(link);
    const html = await page.text();
    expect(page.ok && /<script[^>]+src=/.test(html), 'the installed engine serves the canvas page');

    let answers = '';
    running.stdout.on('data', (chunk) => (answers += chunk));
    /** @param {number} id @param {string} method @param {object} params */
    const ask = async (id, method, params) => {
      running.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
      for (let i = 0; i < 300; i++, await sleep(100)) {
        const line = answers
          .split('\n')
          .slice(0, -1)
          .find((l) => JSON.parse(l).id === id);
        if (line) return JSON.parse(line).result;
      }
      throw new Error(`no answer to ${method}`);
    };
    await ask(1, 'initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'release-check', version: '0' },
    });
    const deck = { path: 'decks/check.deck', title: 'Release check' };
    await ask(2, 'tools/call', { name: 'new_deck', arguments: deck });
    for (const [n, format] of ['pptx', 'pdf', 'html'].entries()) {
      const given = { path: deck.path, format };
      const made = await ask(3 + n, 'tools/call', { name: 'export', arguments: given });
      const file = made.structuredContent?.file;
      const whole = !made.isError && file && !file.includes('\\') && existsSync(join(home, file));
      expect(whole, `it makes a deck and exports it to ${file ?? JSON.stringify(made)}`);
    }
  } finally {
    running.kill();
  }

  // Their fixtures are shell scripts.
  if (!windows) {
    execFileSync('node', [join(here, 'evals-check.mjs'), '--engine', engine], { stdio: 'inherit' });
  }
} finally {
  // Windows lets go of a program's file a moment after the program ends.
  rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

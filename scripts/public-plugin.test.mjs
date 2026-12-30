// @ts-check
// The search must find what may not be published, and the push must never go backwards.
//   node --test scripts/public-plugin.test.mjs
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { findNames, readNames } from './names.mjs';
import {
  makePublic,
  mayEmpty,
  peopleIn,
  publicReadme,
  search,
  searchSecrets,
} from './public-plugin.mjs';

const root = mkdtempSync(join(tmpdir(), 'deck-public-test-'));
after(() => rmSync(root, { recursive: true, force: true }));

/** @param {string} s */
const sha = (s) => createHash('sha256').update(s).digest('hex');
const lists = {
  names: new Set(['larkspur mutual', 'larkspurmutual'].map(sha)),
  people: ['Sam Example', 'sam@mail.example'],
};
const README =
  '# deck\n\nclaude plugin marketplace add ryantsullivan/deck-canvas\n\n## Develop\n\nNotes.\n\n## License\n\n[MIT](LICENSE).\n';

/** @param {string} dir @param {Record<string, string | Buffer>} files */
function write(dir, files) {
  for (const [file, body] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), body);
  }
}

let count = 0;
/** @param {Record<string, string | Buffer>} [more] @param {string} [version] */
function publicTree(more = {}, version = '0.1.9') {
  const from = join(root, `from-${++count}`);
  const out = join(root, `out-${count}`);
  write(from, {
    '.claude-plugin/plugin.json': JSON.stringify({ version, network: { hosts: [] } }),
    'README.md': README,
    LICENSE: 'MIT License',
    'THIRD-PARTY-NOTICES.txt': 'Theirs. This file is written by\nscripts/notices.mjs.\n',
    'packs/neutral/README.md': 'A pack. `docs/PACKS.md` describes\nthe files.\n',
    'scripts/deck-canvas-engine': 'engine',
    'scripts/deck-canvas-engine.exe': 'engine # sourceMappingURL=@ sourceMappingURL=\0',
    'web/index.html': '<p>',
    'web/theme-first.js': 'let t',
    'web/assets/index.js': 'let a=l.ark(s);\n//# sourceMappingURL=index.js.map',
    'web/assets/index.js.map': '{}',
    'web/assets/icon-DmW81p8y.svg': '<svg/>',
    'evals/a/prompt.md': 'Do it.',
  });
  makePublic(from, out);
  write(out, more);
  return out;
}

test('a clean tree passes, without source maps or evals', () => {
  assert.deepEqual(search(publicTree(), lists), []);
});

/** @type {[string, Record<string, string | Buffer>, RegExp][]} */
const FOUND = [
  ['a listed name', { 'skills/a.md': 'For Larkspur\nMutual' }, /listed name/],
  ['a listed name in the page', { 'web/assets/x.js': '"larkspur-mutual"' }, /listed name/],
  ['a listed name in a path', { 'skills/larkspur_mutual.md': '' }, /path holds a listed name/],
  ['a full name', { 'agents/a.md': 'by sam example' }, /committed here/],
  ['an email', { 'web/assets/x.js': 'x="Sam@mail.example"' }, /committed here/],
  ['a full name in a path', { 'skills/sam-example.md': '' }, /path holds the name/],
  ['a private conversation', { 'skills/a.md': 'https://claude.ai/code/x' }, /conversation/],
  ['a private project', { 'skills/a.md': 'https://claude.ai/project/x' }, /conversation/],
  ['a source map', { 'web/assets/index.js.map': '{}' }, /not a file we publish/],
  ['a link to a source map', { 'web/assets/x.css': '/*# sourceMappingURL=x */' }, /a source map/],
  ['another picture in the page', { 'web/assets/x.svg': '<svg/>' }, /not a file we publish/],
  ['source', { 'skills/a.rs': '' }, /not a file we publish/],
  ['another web page', { 'skills/a.html': '' }, /not a file we publish/],
  [
    'a listed name in an example page',
    { 'skills/deck-canvas/pages/a.html': '<p>Larkspur Mutual</p>' },
    /^skills\/deck-canvas\/pages\/a\.html:1: holds a listed name$/,
  ],
  ['a dead link', { 'skills/a.md': '[plan](../docs/PLAN.md)' }, /not there/],
  [
    'notes in a picture',
    {
      'assets/readme/a.png': Buffer.concat([
        Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'),
        Buffer.from([0, 0, 0, 1]),
        Buffer.from('zTXtx0000'),
      ]),
    },
    /notes beside the picture/,
  ],
];
for (const [what, files, problem] of FOUND) {
  test(`the search finds ${what}, and does not repeat it`, () => {
    const problems = search(publicTree(files), lists).join('\n');
    assert.match(problems, problem);
    assert.doesNotMatch(problems, /larkspur.mutual.*listed|sam@|sam example/i);
  });
}

test('a short name counts in a binary only where there is text around it', () => {
  const short = { ...lists, names: new Set([sha('zob')]) };
  const engine = (/** @type {string} */ s) => ({
    'scripts/deck-canvas-engine': `\0\x01${s}\x02\0`,
  });
  assert.deepEqual(search(publicTree(engine('%zob')), short), []);
  assert.match(search(publicTree(engine('made for Zob')), short).join(), /listed name/);
  assert.match(search(publicTree({ 'skills/a.md': 'Zob' }), short).join(), /listed name/);
});

test('minified code does not spell a name by chance, and words do', () => {
  const names = new Set([sha('larks')]);
  assert.deepEqual(findNames('l.ark(s)', names, { code: true }), []);
  assert.deepEqual(findNames('l ark s', names, { code: true }), [1]);
  assert.deepEqual(findNames('l.ark(s)', names), [1]);
});

test('a missing or empty list of names is an error', () => {
  write(root, { 'empty.sha256': '\n' });
  assert.throws(() => readNames(new URL(`file://${root}/empty.sha256`), ''), /no list/);
  assert.throws(() => readNames(new URL(`file://${root}/none.sha256`), ''), /no list/);
  const none = new URL(`file://${root}/none.sha256`);
  const list = readNames(none, 'Larkspur Mutual\n\nsam@mail.example\n');
  assert.deepEqual(findNames('For LarkspurMutual.\nTo Sam@mail.example', list), [1, 2]);
  assert.throws(() => readNames(none, 'a b c d'), /three words/);
});

test('the README gets the public address, or stops', () => {
  const readme = publicReadme(README);
  assert.match(readme, /marketplace add ryantsullivan\/deck-canvas-plugin/);
  assert.match(readme, /\[MIT\]\(LICENSE\)/);
  assert.doesNotMatch(readme, /Develop/);
  assert.equal(publicReadme(readme), readme);
  assert.throws(() => publicReadme('# deck\n'), /how to install/);
  const offline = 'Or unzip the plugin from a\n`Release` run and add that folder.\n\n## Develop';
  assert.match(publicReadme(README.replace('## Develop', offline)), /copy this repository over/);
  assert.throws(() =>
    publicReadme(README.replace('## Develop', 'See a `Release` run.\n\n## Develop')),
  );
});

// Only the rule is tried, on made-up paths, so a mistake in it can empty nothing.
test('a folder worth keeping may not be emptied', () => {
  /** @param {string} out */
  const may = (out) => mayEmpty('/w/repo/out/plugin', out, '/w/repo');
  for (const out of ['/w/repo/out/public', '/w/other', '/w/repository']) assert.ok(may(out), out);
  for (const out of [
    '/',
    '/w',
    '/w/repo',
    '/w/repo/docs',
    '/w/repo/out',
    '/w/repo/out/plugin',
    '/w/repo/out/plugin/x',
  ])
    assert.ok(!may(out), out);
  const clone = join(root, 'clone');
  write(clone, { '.git/HEAD': '' });
  assert.ok(!may(clone));
});

test('authors, committers and co-authors are looked for, and handles and bots are not', () => {
  const repo = join(root, 'people');
  /** @param {string[]} args */
  const git = (...args) => execFileSync('git', args, { cwd: repo });
  mkdirSync(repo);
  git('init', '--quiet');
  /** @param {string} name @param {string} email @param {string} message */
  const commit = (name, email, message) => {
    const who = ['-c', `user.name=${name}`, '-c', `user.email=${email}`];
    execFileSync('git', [...who, 'commit', '--allow-empty', '-qm', message], {
      cwd: repo,
      env: { PATH: process.env.PATH, HOME: root },
    });
  };
  commit(
    'Sam Example',
    'sam@mail.example',
    'Start\n\nCo-authored-by: Ana Sample <ana@mail.example>\nCo-authored-by: Claude Opus 5 <noreply@a.example>',
  );
  commit('handle', '1+handle@users.noreply.github.com', 'More');
  const people = ['Ana Sample', 'Sam Example', 'ana@mail.example', 'sam@mail.example'];
  assert.deepEqual(peopleIn(repo).sort(), people);
});

const gitleaks = spawnSync('gitleaks', ['version']).status === 0;
test('a key is found in text, a drawing and compiled files', { skip: !gitleaks }, () => {
  // The engine's own list of prefixes, as it reads when compiled: with other texts right beside it.
  const list = `${'word'.repeat(12)} ghp_ gho_ ghs_ github_pat_ sk- ${'Word1'.repeat(12)}`;
  searchSecrets(publicTree({ 'web/assets/a.wasm': list }));
  // Made here, so that no file in the repository looks like it holds one.
  const made = createHash('sha256').update('a made-up key').digest('base64').replace(/\W/g, 'x');
  const key = `ghp_${made.slice(0, 36)}`;
  for (const file of [
    'skills/a.md',
    'assets/a.svg',
    'scripts/deck-canvas-engine',
    'scripts/deck-canvas-engine.exe',
    'web/assets/a.wasm',
  ]) {
    const body = Buffer.concat([
      Buffer.from([0, 1, 2]),
      Buffer.from(` ${key} `),
      Buffer.from([0, 255]),
    ]);
    assert.throws(() => searchSecrets(publicTree({ [file]: body })), file);
  }
  const app = `ghs_${key.slice(4)}`;
  /** @type {[string, Record<string, string>][]} */
  const more = [
    ['an app token', { 'skills/a.md': app }],
    [
      'a password beside the word false',
      { 'skills/a.md': `if_false_password = "${made.slice(0, 24)}"` },
    ],
    ['one of two alike paths', { 'skills/a/b.md': key, 'skills/a_b.md': 'Fine.' }],
  ];
  for (const [what, files] of more) {
    assert.throws(() => searchSecrets(publicTree(files)), what);
  }
});

test('the push adds a newer version once and refuses to go back', () => {
  const remote = join(root, 'remote.git');
  /** @param {string[]} args */
  const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' });
  git('init', '--quiet', '--bare', '-b', 'main', remote);
  const seed = join(root, 'seed');
  git('clone', '--quiet', remote, seed);
  write(seed, { 'old.txt': 'gone next time' });
  git('-C', seed, 'add', '.');
  git('-C', seed, '-c', 'user.name=a', '-c', 'user.email=a@a.example', 'commit', '-qm', 'Start');
  git('-C', seed, 'push', '--quiet', 'origin', 'HEAD:main');
  /** @param {string} tree @param {string[]} flags */
  const push = (tree, ...flags) =>
    spawnSync(
      'node',
      [fileURLToPath(new URL('public-push.mjs', import.meta.url)), remote, tree, ...flags],
      {
        encoding: 'utf8',
      },
    );
  const nine = publicTree({}, '0.1.9');
  assert.match(push(nine, '--dry-run').stdout, /would take 0\.1\.9/);
  assert.match(push(nine, '--dry').stderr, /not an option/);
  assert.equal(git('-C', remote, 'log', '--format=%s', 'main'), 'Start\n');
  assert.match(push(nine).stdout, /Published 0\.1\.9/);
  assert.match(push(nine).stdout, /already has 0\.1\.9/);
  assert.match(push(publicTree({ 'skills/a.md': 'x' }, '0.1.9')).stderr, /not newer/);
  assert.match(push(publicTree({}, '0.1.10')).stdout, /Published 0\.1\.10/);
  assert.match(push(publicTree({}, '0.1.9')).stderr, /not newer/);
  assert.equal(
    git('-C', remote, 'log', '--format=%B', 'main').replace(/\n+/g, '\n'),
    'deck-canvas 0.1.10\ndeck-canvas 0.1.9\nStart\n',
  );
  assert.doesNotMatch(git('-C', remote, 'ls-tree', '-r', '--name-only', 'main'), /old\.txt/);
});

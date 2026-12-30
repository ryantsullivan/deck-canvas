// The names check says where a name is and never repeats it, and does not pass on a list it cannot use.
// Run: node --test scripts/check-names.test.mjs
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, test } from 'node:test';

const repo = mkdtempSync(join(tmpdir(), 'names-'));
after(() => rmSync(repo, { recursive: true, force: true }));
mkdirSync(join(repo, 'scripts'));
for (const file of ['names.mjs', 'check-names.mjs']) {
  cpSync(fileURLToPath(new URL(file, import.meta.url)), join(repo, 'scripts', file));
}
writeFileSync(join(repo, 'about-quibblex.md'), 'One\nfor Quibblex\n');
execFileSync('git', ['init', '-q'], { cwd: repo });
execFileSync('git', ['add', '-A'], { cwd: repo });

/** @param {string} list @param {string} [text] */
const check = (list, text) => {
  const { status, stdout, stderr } = spawnSync(
    process.execPath,
    ['scripts/check-names.mjs', ...(text === undefined ? [] : ['--stdin'])],
    { cwd: repo, input: text, encoding: 'utf8', env: { ...process.env, FORBIDDEN_TERMS: list } },
  );
  return { status, said: stdout + stderr };
};

test('what it finds is not repeated, in a path or in words', () => {
  for (const { status, said } of [check('quibblex'), check('quibblex', 'By Quibblex')]) {
    assert.equal(status, 1);
    assert.match(said, /names something/);
    assert.doesNotMatch(said, /quibblex/i);
  }
  assert.match(check('quibblex').said, /^Path 1 of git ls-files:2: /m);
});

test('it says that it read the list when it finds nothing', () => {
  const { status, said } = check('zorblatt');
  assert.equal(status, 0);
  assert.match(said, /list of names was read/);
});

test('a list of hashes, or none, is an error', () => {
  const hash = createHash('sha256').update('quibblex').digest('hex');
  const hashed = check(`zorblatt\n${hash}`);
  assert.equal(hashed.status, 1);
  assert.match(hashed.said, /Line 2 of FORBIDDEN_TERMS is a hash/);
  assert.ok(!hashed.said.includes(hash));
  assert.equal(check(`${hash}  -`).status, 1);
  assert.equal(check('').status, 1);
});

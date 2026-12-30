// @ts-check
// A check may be left out only when its result is known, and nothing may merge before all are.
//   node --test scripts/ci-plan.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { CHECKS, LABEL, counts, markOf, missing, readiness, touches } from './ci-plan.mjs';

/** @param {string} file */
const reached = (file) => Object.keys(CHECKS).filter((check) => counts(check, file));
const all = Object.keys(CHECKS);

test('a change reaches the checks that can notice it', () => {
  assert.deepEqual(reached('docs/PLAN.md'), []);
  assert.deepEqual(reached('CLAUDE.md'), []);
  assert.deepEqual(reached('.github/workflows/evals.yml'), []);
  assert.deepEqual(reached('README.md'), ['engine', 'package']);
  assert.deepEqual(reached('assets/readme/a.png'), ['engine', 'package']);
  assert.deepEqual(reached('assets/icon.svg'), ['canvas', 'engine', 'package']);
  assert.deepEqual(reached('canvas/src/App.tsx'), ['canvas', 'package']);
  assert.deepEqual(reached('skills/deck-canvas/SKILL.md'), ['rust', 'engine', 'package']);
  assert.deepEqual(reached('crates/deck-canvas/src/build.rs'), [
    'rust',
    'canvas',
    'engine',
    'package',
  ]);
  assert.deepEqual(reached('crates/deck-export/src/pdf.rs'), all);
  assert.deepEqual(reached('scripts/fidelity.py'), ['fidelity']);
  assert.deepEqual(reached('scripts/public-push.mjs'), ['package']);
  assert.deepEqual(reached('packs/neutral/pack.json'), all);
});

test('how the checks run, and files nobody listed, count for every check', () => {
  for (const file of [
    '.github/workflows/ci.yml',
    '.github/workflows/package.yml',
    '.github/actions/passed/action.yml',
    'scripts/ci-plan.mjs',
  ]) {
    assert.deepEqual(reached(file), all, file);
  }
  assert.deepEqual(reached('something-new/file.txt'), all);
  assert.deepEqual(reached('Cargo.lock'), all);
});

test('only a change to the packaging needs the packaged plugin', () => {
  assert.equal(touches('package', ['crates/deck-canvas/src/store.rs', 'Cargo.lock']), false);
  assert.equal(touches('package', ['crates/deck-canvas/src/store.rs', 'hooks/hooks.json']), true);
  assert.equal(touches('package', ['.github/workflows/package.yml']), true);
  assert.equal(touches('rust', ['crates/deck-canvas/src/store.rs']), true);
  assert.equal(touches('rust', ['docs/PLAN.md', 'canvas/src/App.tsx']), false);
});

test('a mark changes with content, mode and path, and with nothing that does not count', () => {
  const tree = (id = 'a1', mode = '100644', path = 'canvas/src/App.tsx', note = 'b1') =>
    `${mode} blob ${id}\t${path}\x00100644 blob ${note}\tdocs/PLAN.md\0`;
  const mark = markOf('canvas', tree());
  assert.match(mark, /^passed-canvas-[0-9a-f]{40}$/);
  assert.equal(markOf('canvas', tree('a1', '100644', 'canvas/src/App.tsx', 'b2')), mark);
  assert.notEqual(markOf('canvas', tree('a2')), mark);
  assert.notEqual(markOf('canvas', tree('a1', '100755')), mark);
  assert.notEqual(markOf('canvas', tree('a1', '100644', 'canvas/src/Other.tsx')), mark);
});

test('the slow checks wait for the label and for main', () => {
  const pr = { event: 'pull_request', labels: [LABEL], behind: false };
  assert.equal(readiness(pr).ready, true);
  assert.deepEqual(readiness({ ...pr, labels: ['bug'] }), { ready: false });
  // Being behind is no fault before the label.
  assert.equal(readiness({ ...pr, labels: [], behind: true }).problem, undefined);
  assert.equal(readiness({ ...pr, behind: true }).ready, false);
  assert.match(readiness({ ...pr, behind: true }).problem ?? '', /main has moved/);
  assert.equal(readiness({ event: 'push', labels: [], behind: false }).ready, true);
});

test('the last check passes only when every check passed or had passed before', () => {
  /**
   * @param {string} result
   * @param {string} wanted
   */
  const needs = (result, wanted, ready = 'true', names = 'success') => ({
    names: {
      result: names,
      outputs: { ready, ...Object.fromEntries(all.map((c) => [c, wanted])) },
    },
    ...Object.fromEntries(all.map((c) => [c, { result }])),
  });
  assert.deepEqual(missing(needs('success', 'true')), []);
  assert.deepEqual(missing(needs('skipped', 'false')), []);
  assert.equal(missing(needs('skipped', 'true')).length, all.length);
  assert.equal(missing(needs('skipped', '')).length, all.length);
  assert.equal(missing(needs('failure', 'true')).length, all.length);
  assert.equal(missing(needs('cancelled', 'true')).length, all.length);
  assert.equal(missing(needs('skipped', 'false', 'false')).length, 1);
  assert.equal(missing(needs('success', 'true', 'true', 'failure')).length, 1);
  assert.equal(missing({}).length, 1);
  const { rust: _, ...without } = needs('success', 'true');
  assert.deepEqual(missing(without), ['rust: not in this run']);
});

test('the workflow runs, records and waits for each check', () => {
  const ci = readFileSync(new URL('../.github/workflows/ci.yml', import.meta.url), 'utf8');
  const waits = /needs: \[names, ([^\]]+)\]/.exec(ci)?.[1].split(', ');
  assert.deepEqual(waits, all);
  assert.ok(ci.includes(`github.event.label.name != '${LABEL}'`));
  for (const check of all) {
    const { cache } = CHECKS[check];
    if (cache)
      assert.ok(ci.includes(`key: ${cache}-\${{ runner.os }}-\${{ hashFiles('Cargo.lock') }}`));
    assert.ok(ci.includes(`      ${check}: \${{ steps.plan.outputs.${check} }}`), check);
    assert.ok(ci.includes(`      ${check}-mark: \${{ steps.plan.outputs.${check}-mark }}`), check);
    assert.ok(ci.includes(`    if: needs.names.outputs.${check} == 'true'`), check);
    assert.ok(ci.includes(`mark: \${{ needs.names.outputs.${check}-mark }}`), check);
  }
});

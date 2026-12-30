#!/usr/bin/env node
// @ts-check
/**
 * Runs the eval suite against a real model: assembles the plugin with its engine, then hands over to
 * `claude plugin eval` with the real engine started and its tools granted. See evals/README.md.
 *
 *   node scripts/evals.mjs --model <model> [--engine <binary>] [any option of claude plugin eval]
 */
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { assemble } from './assemble-plugin.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const TREE = join(REPO, 'out/evals-plugin');

const args = process.argv.slice(2);
let engine = join(REPO, 'target/x86_64-unknown-linux-musl/release/deck-canvas-engine');
const at = args.indexOf('--engine');
if (at >= 0) engine = resolve(args.splice(at, 2)[1] ?? '');
if (!existsSync(engine)) {
  console.error(`There is no engine at ${engine}; build it first (see evals/README.md).`);
  process.exit(1);
}
const web = join(REPO, 'canvas/dist');
if (!existsSync(web)) {
  console.error('The canvas page is not built; run pnpm install and pnpm canvas first.');
  process.exit(1);
}
if (!args.includes('--model')) {
  console.error('Name the model with --model, so scores can be compared over time.');
  process.exit(1);
}

const problems = assemble(REPO, TREE, { engine, web });
if (problems.length > 0) {
  console.error(problems.join('\n'));
  process.exit(1);
}

/** @param {string} flag @param {string[]} values */
const unless = (flag, ...values) => (args.includes(flag) ? [] : [flag, ...values]);
const run = spawnSync(
  'claude',
  [
    'plugin',
    'eval',
    TREE,
    '--trust-plugin',
    '--scaffold',
    '--mocks',
    'off',
    // Without the plugin there are no deck tools, so a baseline would only cost money.
    ...unless('--ablation', 'none'),
    ...unless('--threshold', '0.8'),
    ...unless(
      '--output-dir',
      join(REPO, 'evals/results', new Date().toISOString().replace(/[:.]/g, '-')),
    ),
    ...unless('--no-publish'),
    ...args,
    '--allow-tools',
    'mcp__plugin_deck-canvas_engine__*',
  ],
  { stdio: 'inherit' },
);
process.exit(run.status ?? 1);

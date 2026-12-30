#!/usr/bin/env node
// Builds the deck model to WebAssembly (crates/deck-wasm) and puts it where the canvas serves it:
// canvas/src/generated/deck.wasm, which the page imports as a hashed asset.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
execFileSync(
  'cargo',
  ['build', '--locked', '-p', 'deck-wasm', '--target', 'wasm32-unknown-unknown', '--release'],
  { cwd: repo, stdio: 'inherit' },
);
const from = join(repo, 'target/wasm32-unknown-unknown/release/deck_wasm.wasm');
const to = join(repo, 'canvas/src/generated/deck.wasm');
mkdirSync(dirname(to), { recursive: true });
copyFileSync(from, to);
console.log(`canvas/src/generated/deck.wasm: ${Math.round(statSync(to).size / 1024)} KB`);

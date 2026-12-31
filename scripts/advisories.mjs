#!/usr/bin/env node
// @ts-check
/**
 * Fails when a security notice is out for a crate or npm package that is built into the plugin:
 *
 *   node scripts/advisories.mjs
 *
 * The Release workflow runs it, and the checks of a pull request do not, since a new notice can come out on
 * any day. It needs the network, `cargo` and the installed packages. When a notice was looked at and does not
 * matter here, say why under its id in `accepted`.
 */
import { fileURLToPath } from 'node:url';

import { checkAdvisories } from '../vendor/canvas-design/plugin/advisories.mjs';

const fine = await checkAdvisories({
  name: 'deck-canvas',
  repo: fileURLToPath(new URL('..', import.meta.url)),
  builds: [
    ['deck-canvas', 'x86_64-unknown-linux-musl'],
    ['deck-canvas', 'x86_64-pc-windows-gnu'],
    ['deck-wasm', 'wasm32-unknown-unknown'],
  ],
  accepted: {},
});
if (!fine) process.exitCode = 1;

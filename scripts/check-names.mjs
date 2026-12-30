#!/usr/bin/env node
// Fails when the repository, or text given on stdin, holds a name that must stay out
// of it. The list is in a secret (names.mjs), so this check does not spell it out.
//
//   node scripts/check-names.mjs            check every tracked file (names and contents)
//   git log --format=%B | node scripts/check-names.mjs --stdin   check commit messages, PR text
//
// The log of a public repository is public, so what this prints says where a name is and never repeats it.
//
// Words are runs of letters and digits, so `a-b`, `a_b` and `a b` are the same two words.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { findNames, readNames } from './names.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const names = readNames();
// Vendored code is checked in its own repository.
const SKIP = [
  /^vendor\//,
  /(^|\/)Cargo\.lock$/,
  /(^|\/)pnpm-lock\.yaml$/,
  /\.(png|jpg|jpeg|woff2?|ttf|otf|pptx|xlsx|wasm|ico)$/,
];

/** @param {string} text */
const findLines = (text) => findNames(text, names);

let failures = 0;
if (process.argv.includes('--stdin')) {
  const text = readFileSync(0, 'utf8');
  for (const line of findLines(text)) {
    process.stdout.write(`stdin:${line}: names something that must stay out of this repo\n`);
    failures++;
  }
} else {
  const files = execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' })
    .split('\0')
    .filter(Boolean);
  for (const [i, file] of files.entries()) {
    const named = findLines(file).length > 0;
    const shown = named ? `Path ${i + 1} of git ls-files` : file;
    if (named) {
      process.stdout.write(`${shown} names something that must stay out of this repo\n`);
      failures++;
    }
    if (SKIP.some((re) => re.test(file))) continue;
    let text;
    try {
      text = readFileSync(path.join(root, file), 'utf8');
    } catch {
      continue;
    }
    if (text.includes('\0')) continue;
    for (const line of findLines(text)) {
      process.stdout.write(`${shown}:${line}: names something that must stay out of this repo\n`);
      failures++;
    }
  }
}
if (failures) {
  process.stdout.write(
    'Use made-up names or generic words instead, such as "a brand pack" or "your organization".\n',
  );
  process.exit(1);
}
process.stdout.write('The list of names was read, and none of them was found.\n');

// @ts-check
/**
 * Finds the names that must never appear in this repository or in what it publishes. The
 * list comes from the FORBIDDEN_TERMS environment variable, a secret in CI, with one name of up to three
 * words on each line. scripts/names.sha256, when it is there, is a list too, of SHA-256 hashes. Keep that
 * file out of a public repository: short names are easily guessed from their hashes.
 */
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';

/** Whether the list comes from the environment, which can then also hold the names of people. */
export const listGiven = () => Boolean(process.env.FORBIDDEN_TERMS?.trim());

/** The hashes. Having no list, or an empty one, is an error, never a pass. */
export function readNames(
  path = new URL('names.sha256', import.meta.url),
  list = process.env.FORBIDDEN_TERMS ?? '',
) {
  const lines = existsSync(path) ? readFileSync(path, 'utf8').split('\n') : [];
  const names = new Set(lines.map((l) => l.trim()).filter((l) => /^[0-9a-f]{64}$/.test(l)));
  for (const [i, line] of list.split('\n').entries()) {
    const words = line.toLowerCase().match(/[a-z0-9]+/g) ?? [];
    if (words.length > 3) throw new Error(`Line ${i + 1} of FORBIDDEN_TERMS has over three words.`);
    // A hash would be taken for a word that no file holds, and the check would pass without checking.
    if (words.some((w) => /^[0-9a-f]{64}$/.test(w))) {
      throw new Error(`Line ${i + 1} of FORBIDDEN_TERMS is a hash. Write the name itself.`);
    }
    if (words.length > 0) names.add(sha(words.join(' '))).add(sha(words.join('')));
  }
  if (names.size === 0) {
    throw new Error('There is no list of names (FORBIDDEN_TERMS), so nothing can be checked.');
  }
  return names;
}

/** @type {Map<string, string>} */
const hashes = new Map();
/** @param {string} s */
function sha(s) {
  let hash = hashes.get(s);
  if (!hash) hashes.set(s, (hash = createHash('sha256').update(s).digest('hex')));
  return hash;
}

/**
 * The 1-based line numbers where a banned name starts. Words are runs of letters and digits, taken
 * across line breaks, so a two-word name wrapped onto the next line is still found. Each word,
 * and each run of two or three neighbouring words (joined by a space and run together), is checked.
 * In `code` that was minified, words run together only across spaces, dashes and underscores, since
 * `a.b(c)` spells short names by chance.
 * @param {string} text
 * @param {Set<string>} names
 * @param {{ code?: boolean }} [options]
 * @returns {number[]}
 */
export function findNames(text, names, { code = false } = {}) {
  /** @type {{ word: string, line: number, joins: boolean }[]} */
  const words = [];
  let line = 1;
  let end = 0;
  const lower = text.toLowerCase();
  for (const match of lower.matchAll(/[a-z0-9]+/g)) {
    const between = lower.slice(end, match.index);
    line += between.split('\n').length - 1;
    words.push({ word: match[0], line, joins: !code || /^[\s_-]*$/.test(between) });
    end = match.index + match[0].length;
  }
  /** @type {Set<number>} */
  const hits = new Set();
  for (let i = 0; i < words.length; i++) {
    for (let n = 1; n <= 3 && i + n <= words.length; n++) {
      const run = words.slice(i, i + n);
      const joins = n > 1 && run.slice(1).every((w) => w.joins);
      const spelled = run.map((w) => w.word);
      if (names.has(sha(spelled.join(' '))) || (joins && names.has(sha(spelled.join(''))))) {
        hits.add(run[0].line);
      }
    }
  }
  return [...hits].sort((x, y) => x - y);
}

#!/usr/bin/env node
// @ts-check
/**
 * Adds a searched public plugin tree to the `release` branch, where people install from, as its next
 * commit:
 *
 *   node scripts/public-push.mjs <git address> <tree>
 *
 * The branch holds only the built files and starts with a commit of its own, so installing never fetches
 * the source. It never forces: when the branch already has a newer version, or the same version with other
 * files, it stops. Running it again after a success changes nothing.
 */
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const BRANCH = 'refs/heads/release';

const [address, tree] = process.argv.slice(2);
if (!address || !tree) throw new Error('Give the git address and the tree.');

/** @param {string} root @returns {string} */
const versionIn = (root) =>
  JSON.parse(readFileSync(join(root, '.claude-plugin/plugin.json'), 'utf8')).version;
/** @param {string} a @param {string} b */
const newer = (a, b) => a.localeCompare(b, 'en', { numeric: true }) > 0;

const version = versionIn(tree);
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`"${version}" is not a version number.`);
if (/not released yet/i.test(readFileSync(join(tree, 'README.md'), 'utf8'))) {
  throw new Error('README.md says that nothing is released yet. Take that out on main first.');
}
const work = mkdtempSync(join(tmpdir(), 'deck-public-'));
/** @param {string[]} args */
const git = (...args) =>
  execFileSync('git', args, {
    cwd: work,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
  }).trim();

try {
  git('init', '--quiet');
  // Asked first, so that a failed fetch is never taken for a branch that is not there.
  if (git('ls-remote', address, BRANCH) !== '') {
    git('fetch', '--quiet', '--depth', '1', address, BRANCH);
    git('checkout', '--quiet', '--detach', 'FETCH_HEAD');
  }
  const was = existsSync(join(work, '.claude-plugin/plugin.json')) ? versionIn(work) : '0.0.0';
  for (const entry of readdirSync(work)) {
    if (entry !== '.git') rmSync(join(work, entry), { recursive: true });
  }
  cpSync(tree, work, { recursive: true });
  git('add', '--all', '--force');
  if (git('status', '--porcelain') === '') {
    console.log(`The release branch already has ${version}.`);
  } else if (!newer(version, was)) {
    throw new Error(`Version ${version} is not newer than the published ${was}. Start a new run.`);
  } else {
    git('config', 'user.name', 'github-actions[bot]');
    git('config', 'user.email', '41898282+github-actions[bot]@users.noreply.github.com');
    git('commit', '--quiet', '-m', `deck-canvas ${version}`);
    git('push', '--quiet', address, `HEAD:${BRANCH}`);
    console.log(`Published ${version} to the release branch.`);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}

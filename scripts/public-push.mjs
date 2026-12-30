#!/usr/bin/env node
// @ts-check
/**
 * Adds a searched public plugin tree to the public repository as its next commit:
 *
 *   node scripts/public-push.mjs <git address> <tree> [--dry-run]
 *
 * The commit holds the built files and the version number, and nothing about where they came from.
 * It never forces: when the public repository already has a newer version, or the same version with
 * other files, it stops. Running it again after a success changes nothing. With --dry-run it does all
 * of that and asks the public repository to take the push, but sends nothing.
 */
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [address, tree, flag] = process.argv.slice(2);
if (!address || !tree) throw new Error('Give the git address and the tree.');
if (flag && flag !== '--dry-run') throw new Error(`"${flag}" is not an option.`);

/** @param {string} root @returns {string} */
const versionIn = (root) =>
  JSON.parse(readFileSync(join(root, '.claude-plugin/plugin.json'), 'utf8')).version;
/** @param {string} a @param {string} b */
const newer = (a, b) => a.localeCompare(b, 'en', { numeric: true }) > 0;

const version = versionIn(tree);
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`"${version}" is not a version number.`);
const work = mkdtempSync(join(tmpdir(), 'deck-public-'));
/** @param {string[]} args */
const git = (...args) =>
  execFileSync('git', args, {
    cwd: work,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
  }).trim();

try {
  git('clone', '--quiet', '--depth', '1', '--branch', 'main', address, '.');
  const was = existsSync(join(work, '.claude-plugin/plugin.json')) ? versionIn(work) : '0.0.0';
  for (const entry of readdirSync(work)) {
    if (entry !== '.git') rmSync(join(work, entry), { recursive: true });
  }
  cpSync(tree, work, { recursive: true });
  git('add', '--all', '--force');
  if (git('status', '--porcelain') === '') {
    console.log(`The public repository already has ${version}.`);
  } else if (!newer(version, was)) {
    throw new Error(`Version ${version} is not newer than the public ${was}. Start a new run.`);
  } else {
    git('config', 'user.name', 'github-actions[bot]');
    git('config', 'user.email', '41898282+github-actions[bot]@users.noreply.github.com');
    git('commit', '--quiet', '-m', `deck-canvas ${version}`);
    git('push', '--quiet', ...(flag ? [flag] : []), 'origin', 'HEAD:refs/heads/main');
    console.log(
      flag
        ? `The public repository would take ${version}. Nothing was sent.`
        : `Published ${version} to the public repository.`,
    );
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}

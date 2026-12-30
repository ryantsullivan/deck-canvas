#!/usr/bin/env node
// @ts-check
// Decides which checks a CI run needs, so that GitHub's minutes go only to code that has not passed yet.
//
//   node scripts/ci-plan.mjs plan   says for each slow check whether to run it, as step outputs
//   node scripts/ci-plan.mjs gate   fails until everything this version needs has passed
//
// The slow checks wait for the "ready to merge" label on a pull request. Each check has a mark: a hash of
// every file that can change its result. A check that passes uploads a tiny artifact named after its mark, and
// a later run on the same files, in a pull request or on main, finds that artifact and does not repeat the
// check. When anything is in doubt, the check runs.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const LABEL = 'ready to merge';

/** What counts for every check, whatever its own list says: how the checks are run. */
const ALWAYS = [/^\.github\/(workflows\/(ci|package)\.yml$|actions\/)/, /^scripts\/ci-/];

/** Notes for developers, the other workflows, and scripts that only the name check or people run. */
const NOTES = [
  /^docs\//,
  /^CLAUDE\.md$/,
  /^\.github\//,
  /^scripts\/(check-names\.(test\.)?mjs|design-sync\.mjs|icons\.mjs|evals\.mjs)$/,
];
const PLUGIN_TEXT = [/^(README|LICENSE)/, /^assets\//, /^evals\//, /^\.claude-plugin\//];
const PAGE = [/^canvas\//, /^(package\.json|pnpm-|\.prettier)/];

/**
 * The slow checks, by the id of their job. `ignores` lists files that cannot change the result, so a new
 * kind of file counts until someone lists it here. `when` says which changes in a pull request need the check
 * at all. `cache` is the cache of compiled crates that the check keeps on main.
 * @type {Record<string, { ignores: RegExp[], when?: RegExp[], cache?: string }>}
 */
export const CHECKS = {
  // The tests read skills/, agents/, hooks/, packs/ and examples/.
  rust: {
    cache: 'rust',
    ignores: [...NOTES, ...PLUGIN_TEXT, ...PAGE, /^scripts\//, /^THIRD-PARTY-NOTICES/],
  },
  canvas: {
    cache: 'canvas',
    // The page carries assets/icon.svg. The engine check looks at the README in the same way.
    ignores: [
      ...NOTES,
      /^README\.md$/,
      /^(assets\/readme|evals)\//,
      /^(skills|agents)\//,
      /^scripts\/(ooxml\/|public|names|fidelity\.py$|release-check\.mjs$|evals-check\.mjs$)/,
    ],
  },
  engine: {
    cache: 'musl',
    ignores: [
      ...NOTES,
      ...PAGE,
      /^scripts\/(ooxml\/|public|names|fidelity\.py$|release-check\.mjs$)/,
    ],
  },
  fidelity: {
    ignores: [
      ...NOTES,
      ...PLUGIN_TEXT,
      ...PAGE,
      /^(skills|agents|hooks)\//,
      /^crates\/deck-(canvas|wasm)\/(src|tests)\//,
      /^scripts\/(?!ooxml\/|fidelity\.py$)/,
      /^THIRD-PARTY-NOTICES/,
    ],
  },
  // The whole plugin is built, but only a change to the packaging needs that before a release. Main is
  // packaged by the Release workflow, which someone starts by hand.
  package: {
    ignores: [...NOTES, /^scripts\/(ooxml\/|fidelity\.py$|evals-check\.mjs$)/],
    when: [
      /^\.claude-plugin\//,
      /^\.mcp\.json$/,
      /^(hooks|assets|skills|agents|packs)\//,
      /^crates\/deck-canvas\/src\/process\.rs$/,
      /^scripts\/(assemble-plugin|release-check)\.mjs$/,
      /^scripts\/(names|public)/,
      /^README\.md$/,
    ],
  },
};

/**
 * Whether a file can change what a check finds.
 * @param {string} check
 * @param {string} file
 */
export function counts(check, file) {
  return ALWAYS.some((re) => re.test(file)) || !CHECKS[check].ignores.some((re) => re.test(file));
}

/**
 * Whether a change to these files needs the check at all.
 * @param {string} check
 * @param {string[]} changed
 */
export function touches(check, changed) {
  const { when } = CHECKS[check];
  const needs = when && [...ALWAYS, ...when];
  return changed.some((file) => (needs ? needs.some((re) => re.test(file)) : counts(check, file)));
}

/**
 * The mark of a check: its name and a hash of the mode, content and path of every file that counts.
 * @param {string} check
 * @param {string} tree what `git ls-tree -r -z` says
 */
export function markOf(check, tree) {
  const hash = createHash('sha256');
  for (const entry of tree.split('\0')) {
    if (entry && counts(check, entry.slice(entry.indexOf('\t') + 1))) hash.update(`${entry}\0`);
  }
  return `passed-${check}-${hash.digest('hex').slice(0, 40)}`;
}

/**
 * @param {{ event: string, labels: string[], behind: boolean }} run
 * @returns {{ ready: boolean, problem?: string }}
 */
export function readiness({ event, labels, behind }) {
  if (event !== 'pull_request') return { ready: true };
  if (!labels.includes(LABEL)) return { ready: false };
  if (behind) {
    return {
      ready: false,
      problem:
        'main has moved on. Bring it into this branch and push once, and the slow checks run.',
    };
  }
  return { ready: true };
}

/**
 * What is still missing before this version may merge.
 * @param {Record<string, { result: string, outputs?: Record<string, string> }>} needs
 * @returns {string[]}
 */
export function missing(needs) {
  const plan = needs.names;
  if (plan?.result !== 'success')
    return ['The names check, which also plans the others, has not passed.'];
  if (plan.outputs?.ready !== 'true') {
    return [`The slow checks have not run yet. They start with the "${LABEL}" label.`];
  }
  return Object.keys(CHECKS).flatMap((check) => {
    const result = needs[check]?.result;
    const wanted = plan.outputs?.[check];
    if (result === 'success' || (result === 'skipped' && wanted === 'false')) return [];
    return [`${check}: ${result ?? 'not in this run'}`];
  });
}

/** @param {string[]} args */
const git = (...args) =>
  execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });

/** @param {string} branch */
function isBehind(branch) {
  // What is checked out is the branch already joined with main, so look at the branch itself.
  try {
    git('merge-base', '--is-ancestor', `origin/${branch}`, process.env.HEAD_SHA ?? '');
    return false;
  } catch {
    return true;
  }
}

/**
 * @param {string} path
 * @returns {Promise<any>}
 */
async function github(path) {
  const { GITHUB_API_URL, GITHUB_REPOSITORY, GITHUB_TOKEN } = process.env;
  const answer = await fetch(`${GITHUB_API_URL}/repos/${GITHUB_REPOSITORY}/actions/${path}`, {
    headers: { authorization: `Bearer ${GITHUB_TOKEN}`, accept: 'application/vnd.github+json' },
    signal: AbortSignal.timeout(20_000),
  });
  if (!answer.ok) throw new Error(`GitHub answered ${answer.status}`);
  return answer.json();
}

/**
 * The run in which these same files passed this check, if there is one.
 * @param {string} mark
 * @returns {Promise<number | undefined>}
 */
async function passedIn(mark) {
  const { artifacts } = await github(`artifacts?name=${mark}`);
  // Not from a fork, which could upload any name.
  return artifacts.find(
    (/** @type {any} */ a) =>
      a.name === mark &&
      !a.expired &&
      a.workflow_run?.head_repository_id === a.workflow_run?.repository_id,
  )?.workflow_run.id;
}

/**
 * Whether main holds the crates compiled for this Cargo.lock. A pull request can use only its own caches and
 * main's, so when main has none, main runs the check once more to leave one.
 * @param {string | undefined} cache
 */
async function isCached(cache) {
  if (!cache) return true;
  const key = `${cache}-${process.env.RUNNER_OS}-${process.env.LOCK}`;
  const { actions_caches: found } = await github(`caches?key=${key}&ref=refs/heads/main`);
  return found.some((/** @type {any} */ c) => c.key === key);
}

/**
 * @param {string} check
 * @param {string} mark
 * @param {{ ready: boolean, changed: string[] | null }} run `changed` is null on main
 * @returns {Promise<{ run: boolean, why: string }>}
 */
async function decide(check, mark, { ready, changed }) {
  if (!ready) return { run: false, why: 'waits' };
  if (changed ? !touches(check, changed) : CHECKS[check].when) {
    return { run: false, why: 'not needed for this change' };
  }
  try {
    const before = await passedIn(mark);
    if (!before) return { run: true, why: 'runs' };
    if (!changed && !(await isCached(CHECKS[check].cache))) {
      return { run: true, why: 'runs, to leave its compiled crates on main' };
    }
    return { run: false, why: `already passed on these files, in run ${before}` };
  } catch (e) {
    return { run: true, why: `runs, because its past could not be looked up: ${e}` };
  }
}

async function plan() {
  const event = process.env.GITHUB_EVENT_NAME ?? '';
  const pull = event === 'pull_request';
  const base = process.env.GITHUB_BASE_REF || 'main';
  const { ready, problem } = readiness({
    event,
    labels: JSON.parse(process.env.LABELS || 'null') ?? [],
    behind: pull && isBehind(base),
  });
  const changed = pull
    ? git('diff', '--name-only', '--no-renames', '-z', `origin/${base}...${process.env.HEAD_SHA}`)
        .split('\0')
        .filter(Boolean)
    : null;
  const tree = git('ls-tree', '-r', '-z', '--full-tree', 'HEAD');
  const out = [`ready=${ready}`];
  for (const check of Object.keys(CHECKS)) {
    const mark = markOf(check, tree);
    const { run, why } = await decide(check, mark, { ready, changed });
    console.log(`${check}: ${why}`);
    out.push(`${check}=${run}`, `${check}-mark=${mark}`);
  }
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${out.join('\n')}\n`);
  if (problem) {
    console.log(`::error::${problem}`);
    process.exit(1);
  }
}

function gate() {
  const left = missing(JSON.parse(process.env.NEEDS ?? '{}'));
  for (const line of left) console.log(`::error::${line}`);
  if (left.length) process.exit(1);
  console.log('Everything this version needs has passed.');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv[2] === 'plan') await plan();
  else if (process.argv[2] === 'gate') gate();
  else {
    console.error('Usage: node scripts/ci-plan.mjs plan|gate');
    process.exit(2);
  }
}

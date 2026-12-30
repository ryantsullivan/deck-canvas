#!/usr/bin/env node
// @ts-check
/**
 * Assembles the installable plugin tree: the plugin files from the repo root plus the built engine
 * (`scripts/deck-canvas-engine` for Linux and the same name with `.exe` for Windows) and canvas page
 * (`web/`), and nothing a developer needs (sources, tests, CLAUDE.md, node_modules, vendor). CI validates this tree with
 * `claude plugin validate --strict`, and the release workflow publishes the public form of it
 * (public-plugin.mjs).
 *
 *   node scripts/assemble-plugin.mjs [--out out/plugin] [--engine <binary>]
 *                                    [--engine-windows <exe>] [--web <dir>]
 *                                    [--require-built] [--build <n>]
 *
 * `--build` sets the patch number of the manifest version to the release build number (`0.1.0`
 * becomes `0.1.57`), so each release compares as newer and installs from the release branch update.
 */
import {
  chmodSync,
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/** What ships, relative to the repo root. Directories are copied whole, minus {@link EXCLUDE}. */
export const SHIPPED = [
  '.claude-plugin',
  '.mcp.json',
  'skills',
  'agents',
  'hooks',
  'packs',
  'evals',
  'assets',
  'README.md',
  'LICENSE',
  'THIRD-PARTY-NOTICES.txt',
];

/**
 * Where the built engine and canvas page go in the plugin. Never a top-level bin/. The plugin's files
 * name the engine without `.exe`: Linux runs that file, and Windows finds the one with `.exe` beside it.
 */
export const ENGINE = 'scripts/deck-canvas-engine';
export const ENGINE_WINDOWS = `${ENGINE}.exe`;
export const WEB = 'web';

/** Paths inside shipped folders that stay behind. */
export const EXCLUDE = [/^hooks\/test(\/|$)/, /^evals\/results(\/|$)/, /(^|\/)\.DS_Store$/];

/** A single shipped file larger than this is a mistake (the static engine is tens of MB at most). */
const MAX_FILE_BYTES = 100 * 1024 * 1024;

/**
 * Copies the plugin into `out` and returns the problems found in the result (empty when it is fine).
 * @param {string} repo
 * @param {string} out
 * @param {{ requireBuilt?: boolean, build?: string, engine?: string, engineWindows?: string, web?: string }} [options]
 * @returns {string[]}
 */
export function assemble(repo, out, options = {}) {
  // The output folder is emptied first, so it must be outside the repo or under its out/ folder.
  const fromOut = relative(out, repo);
  const fromRepo = relative(repo, out);
  const holdsRepo = fromOut === '' || (!fromOut.startsWith('..') && !isAbsolute(fromOut));
  const inRepo = !fromRepo.startsWith('..') && !isAbsolute(fromRepo);
  if (holdsRepo || (inRepo && !/^out([\\/]|$)/.test(fromRepo))) {
    throw new Error(
      `Refusing to assemble into ${out}: use a folder under out/ or outside the repo.`,
    );
  }
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  for (const entry of SHIPPED) {
    const from = join(repo, entry);
    if (!existsSync(from)) continue;
    cpSync(from, join(out, entry), {
      recursive: true,
      filter: (source) => {
        const rel = relative(repo, source).split('\\').join('/');
        return !EXCLUDE.some((pattern) => pattern.test(rel));
      },
    });
  }
  if (options.engine) {
    mkdirSync(join(out, dirname(ENGINE)), { recursive: true });
    cpSync(options.engine, join(out, ENGINE));
    chmodSync(join(out, ENGINE), 0o755);
  }
  if (options.engineWindows) {
    mkdirSync(join(out, dirname(ENGINE_WINDOWS)), { recursive: true });
    cpSync(options.engineWindows, join(out, ENGINE_WINDOWS));
  }
  if (options.web) cpSync(options.web, join(out, WEB), { recursive: true });
  // Git on Windows would otherwise change the line ends of every text file when it installs this.
  writeFileSync(join(out, '.gitattributes'), '* -text\n');
  if (options.build) stampVersion(out, options.build);
  listItself(out);
  forReaders(out);
  return checkTree(out, options);
}

/**
 * People install from the marketplace that all the canvas plugins share, in a repository of its own. The
 * tree is also a marketplace that lists only itself, so a copy of the folder installs with no network.
 * @param {string} out
 */
function listItself(out) {
  const manifest = readJson(join(out, '.claude-plugin/plugin.json'));
  if (!manifest) return;
  const { name, author, description } = manifest;
  const catalog = {
    name,
    owner: author,
    metadata: { description: `${name}, from a copy of its folder.` },
    plugins: [{ name, source: './', description }],
  };
  writeFileSync(
    join(out, '.claude-plugin/marketplace.json'),
    JSON.stringify(catalog, null, 2) + '\n',
  );
}

/**
 * People who install the plugin see its README without the source, so the parts between
 * `<!-- source-only -->` and `<!-- /source-only -->` stay behind.
 * @param {string} out
 */
function forReaders(out) {
  const path = join(out, 'README.md');
  if (!existsSync(path)) return;
  const text = readFileSync(path, 'utf8');
  writeFileSync(path, text.replace(/<!-- source-only -->.*?<!-- \/source-only -->\n*/gs, ''));
}

/**
 * Checks that a README reads well on its own: every picture and file it links to is there, and
 * nothing meant for the source is left.
 * @param {string} root
 * @returns {string[]}
 */
function readmeProblems(root) {
  const path = join(root, 'README.md');
  if (!existsSync(path)) return ['README.md: missing'];
  const text = readFileSync(path, 'utf8');
  const problems = [];
  if (text.includes('source-only')) problems.push('README.md: a source-only mark has no pair');
  for (const [, link = ''] of text.matchAll(/\]\(([^)\s]+)\)/g)) {
    if (/^(https?:|#)/.test(link) || existsSync(join(root, link))) continue;
    problems.push(`README.md: links to ${link}, which is not shipped`);
  }
  return problems;
}

/**
 * @param {string} out
 * @param {string} build
 */
function stampVersion(out, build) {
  if (!/^\d+$/.test(build)) throw new Error(`Bad build number "${build}"`);
  const path = join(out, '.claude-plugin/plugin.json');
  const manifest = JSON.parse(readFileSync(path, 'utf8'));
  const [major = '0', minor = '0'] = String(manifest.version ?? '0.0.0').split(/[.+-]/);
  manifest.version = `${major}.${minor}.${build}`;
  writeFileSync(path, JSON.stringify(manifest, null, 2) + '\n');
}

/**
 * Checks an assembled tree: no node_modules, links or oversized files, no top-level bin/, no network
 * hosts, and every file the MCP config and hooks run is present.
 * @param {string} root
 * @param {{ requireBuilt?: boolean }} [options]
 * @returns {string[]}
 */
export function checkTree(root, options = {}) {
  const problems = [];
  for (const file of walk(root)) {
    const rel = relative(root, file).split('\\').join('/');
    const stat = lstatSync(file);
    if (rel.split('/').includes('node_modules'))
      problems.push(`${rel}: node_modules must not ship`);
    else if (stat.isSymbolicLink()) problems.push(`${rel}: symbolic links do not survive install`);
    else if (stat.size > MAX_FILE_BYTES) problems.push(`${rel}: ${stat.size} bytes is too large`);
  }
  if (existsSync(join(root, 'bin'))) problems.push('bin/: a top-level bin/ folder is not allowed');
  if (options.requireBuilt && !existsSync(join(root, WEB, 'index.html'))) {
    problems.push(`${WEB}/index.html: the canvas page is missing`);
  }
  if (options.requireBuilt && !existsSync(join(root, ENGINE_WINDOWS))) {
    problems.push(`${ENGINE_WINDOWS}: the engine for Windows is missing`);
  }

  const manifest = readJson(join(root, '.claude-plugin/plugin.json'));
  if (!manifest) problems.push('.claude-plugin/plugin.json: missing or not valid JSON');
  else if (!Array.isArray(manifest.network?.hosts) || manifest.network.hosts.length > 0) {
    problems.push('.claude-plugin/plugin.json: network.hosts must be an empty list');
  }
  if (manifest?.icon && !existsSync(join(root, manifest.icon))) {
    problems.push(`${manifest.icon}: the icon the manifest names is not shipped`);
  }
  for (const file of ['LICENSE', 'THIRD-PARTY-NOTICES.txt']) {
    if (!existsSync(join(root, file))) problems.push(`${file}: missing`);
  }

  problems.push(...readmeProblems(root));

  /** @type {string[]} */
  const runs = [];
  const mcp = readJson(join(root, '.mcp.json'));
  for (const server of Object.values(mcp?.mcpServers ?? {})) {
    runs.push(server.command, ...(server.args ?? []));
  }
  const hooks = readJson(join(root, 'hooks/hooks.json'));
  for (const groups of Object.values(hooks?.hooks ?? {})) {
    for (const group of /** @type {any[]} */ (groups)) {
      for (const hook of group.hooks ?? []) runs.push(hook.command, ...(hook.args ?? []));
    }
  }
  for (const arg of runs) {
    if (typeof arg !== 'string' || !arg.includes('${CLAUDE_PLUGIN_ROOT}')) continue;
    const rel = arg.replace(/^.*\$\{CLAUDE_PLUGIN_ROOT\}\/?/, '');
    const built = rel === ENGINE || rel === WEB || rel.startsWith(`${WEB}/`);
    if (built && !options.requireBuilt) continue;
    if (!existsSync(join(root, rel))) problems.push(`${rel}: run by the plugin but not shipped`);
  }
  return problems;
}

/**
 * @param {string} dir
 * @returns {Generator<string>}
 */
function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    yield path;
    if (entry.isDirectory()) yield* walk(path);
  }
}

/**
 * @param {string} path
 * @returns {any}
 */
function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return null;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..');
  const outIndex = args.indexOf('--out');
  const outArg = outIndex >= 0 ? args[outIndex + 1] : 'out/plugin';
  if (!outArg || outArg.startsWith('--')) {
    console.error('--out needs a folder, such as --out out/plugin');
    process.exit(1);
  }
  const out = resolve(outArg);
  /** @param {string} flag */
  const value = (flag) => {
    const i = args.indexOf(flag);
    return i >= 0 ? args[i + 1] : undefined;
  };
  const engine = value('--engine');
  const engineWindows = value('--engine-windows');
  const web = value('--web');
  const problems = assemble(repo, out, {
    requireBuilt: args.includes('--require-built'),
    build: value('--build'),
    engine: engine && resolve(engine),
    engineWindows: engineWindows && resolve(engineWindows),
    web: web && resolve(web),
  });
  if (problems.length > 0) {
    console.error(`The plugin tree in ${out} has ${problems.length} problem(s):`);
    for (const problem of problems) console.error(`- ${problem}`);
    process.exit(1);
  }
  console.log(`Assembled the plugin in ${out}`);
}

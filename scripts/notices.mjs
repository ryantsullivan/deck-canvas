#!/usr/bin/env node
// @ts-check
/**
 * Writes THIRD-PARTY-NOTICES.txt, which ships with the plugin: the licence of every library built into
 * the engine binary, the deck model's WebAssembly and the canvas page.
 *
 *   node scripts/notices.mjs           write the file
 *   node scripts/notices.mjs --check   fail when the file is out of date (CI)
 *
 * Rust crates come from `cargo metadata` and npm packages from node_modules, so run `pnpm install`
 * first. What the Rust toolchain itself links in is in scripts/notices/toolchain.txt, kept by hand.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const OUT = join(repo, 'THIRD-PARTY-NOTICES.txt');
/** Where Vite's licence goes on to list what the tool itself contains, which is not in the page. */
const BUILD_TOOL_PARTS = '# Licenses of bundled dependencies';
const LICENCE_FILE = /^(licen[cs]e|copying|copyright|notice|unlicense)/i;
/** Files that name other people's work inside a package. They are kept whichever licence is taken. */
const OTHERS = /notice|copyright|third.?party/i;
const RULE = '-'.repeat(96);

/** @typedef {{ name: string, version: string, licence: string, authors: string[], dir: string }} Package */

/** What each build links in: a crate of this workspace and the target it is built for. */
const BUILDS = [
  ['deck-canvas', 'x86_64-unknown-linux-musl'],
  ['deck-canvas', 'x86_64-pc-windows-gnu'],
  ['deck-wasm', 'wasm32-unknown-unknown'],
];

/**
 * The crates from a registry that a build links in. Build scripts' and tests' own crates are left out.
 * @param {string} root
 * @param {string} target
 * @returns {Package[]}
 */
function crates(root, target) {
  const json = execFileSync(
    'cargo',
    ['metadata', '--locked', '--format-version', '1', '--filter-platform', target],
    { cwd: repo, encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'inherit'] },
  );
  const { packages, resolve: graph } = JSON.parse(json);
  const byId = new Map(packages.map((/** @type {any} */ p) => [p.id, p]));
  const nodes = new Map(graph.nodes.map((/** @type {any} */ n) => [n.id, n]));
  const seen = new Set();
  const todo = [packages.find((/** @type {any} */ p) => p.name === root).id];
  while (todo.length > 0) {
    const id = todo.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((/** @type {any} */ k) => k.kind === null)) todo.push(dep.pkg);
    }
  }
  return (
    [...seen]
      .map((id) => byId.get(id))
      // A path crate is our own, except a library that the engine keeps a changed copy of.
      .filter((p) => p.source !== null || isCopy(dirname(p.manifest_path)))
      .map((p) => ({
        name: p.name,
        version: p.version,
        licence: p.license ?? 'see below',
        authors: p.authors,
        dir: dirname(p.manifest_path),
      }))
  );
}

/**
 * Whether a folder holds a copy of someone else's library, which comes with its licence.
 * @param {string} dir
 */
const isCopy = (dir) =>
  /[\\/]engine[\\/]patches[\\/]/.test(dir) && readdirSync(dir).some((f) => LICENCE_FILE.test(f));

/**
 * The npm packages the page can bundle: the dependencies, all the way down, of the page and of the
 * design system. A package that is only types has nothing in the page.
 * @returns {Package[]}
 */
function npm() {
  /** @type {Map<string, Package>} */
  const found = new Map();
  /** @param {string} dir */
  const add = (dir) => {
    const manifest = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
    const own = !dir.includes('node_modules');
    found.set(dir, {
      name: manifest.name,
      version: manifest.version,
      licence: own ? '' : (manifest.license ?? 'see below'),
      authors: [manifest.author?.name ?? manifest.author].filter(Boolean),
      dir,
    });
    return manifest;
  };
  /** @param {string} dir */
  const visit = (dir) => {
    if (found.has(dir)) return;
    const manifest = add(dir);
    const optional = Object.keys(manifest.peerDependenciesMeta ?? {});
    const names = [
      ...Object.keys(manifest.dependencies ?? {}),
      ...Object.keys(manifest.peerDependencies ?? {}).filter((n) => !optional.includes(n)),
    ];
    for (const name of names) {
      if (!name.startsWith('@types/')) visit(find(name, dir));
    }
  };
  const page = join(repo, 'canvas');
  visit(page);
  // The build tools write helpers of their own into the page. What they depend on stays out of it.
  const vite = find('vite', page);
  add(vite);
  add(find('rolldown', vite));
  return [...found.values()].filter((p) => p.licence !== '');
}

/**
 * Where Node finds a package from a folder.
 * @param {string} name
 * @param {string} from
 */
function find(name, from) {
  for (let dir = from; ; dir = dirname(dir)) {
    const at = join(dir, 'node_modules', name);
    if (existsSync(at)) return realpathSync(at);
    if (dir === dirname(dir)) throw new Error(`${name}, used by ${from}, is not installed`);
  }
}

/**
 * The licence text to show. Where a package may be used under MIT or another licence, MIT is taken.
 * @param {Package} p
 */
function text(p) {
  let files = readdirSync(p.dir)
    .filter((f) => LICENCE_FILE.test(f) && !/\.(html|rs|js)$/i.test(f))
    .sort();
  const choice = !/ AND /.test(p.licence) && /(^|[\s/(])MIT($|[\s/)])/.test(p.licence);
  if (choice && files.some((f) => /mit/i.test(f))) {
    files = files.filter((f) => /mit/i.test(f) || OTHERS.test(f));
  }
  const texts = files
    .map((f) => tidy(readFileSync(join(p.dir, f), 'utf8').split(BUILD_TOOL_PARTS)[0]))
    .filter(Boolean);
  if (texts.length > 0) return texts.join('\n\n');
  if (!choice) throw new Error(`${p.name} ${p.version} (${p.licence}) has no licence file`);
  const by = p.authors.map((a) => a.replace(/\s*<[^>]*>/, '')).join(', ');
  return `Copyright (c) ${by || `the ${p.name} authors`}\n\n${MIT}`;
}

/** @param {string} s */
const tidy = (s) =>
  s
    .replace(/^\uFEFF/, '')
    .replace(/\r\n?/g, '\n')
    .replace(/[ \t]+$/gm, '')
    .replace(/^\n+|\n+$/g, '');

const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial
portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT
LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

/** One entry for each licence text, naming every package that has it. */
function notices() {
  const packages = [...BUILDS.flatMap(([root, target]) => crates(root, target)), ...npm()];
  /** @type {Map<string, Set<string>>} */
  const byText = new Map();
  for (const p of packages) {
    const body = text(p);
    if (!byText.has(body)) byText.set(body, new Set());
    byText.get(body)?.add(`${p.name} ${p.version} (${p.licence})`);
  }
  const entries = [...byText]
    .map(([body, names]) => ({ names: [...names].sort(), body }))
    .sort((a, b) => (a.names[0] < b.names[0] ? -1 : 1));
  const intro = `Third-party notices

deck-canvas includes the open-source software below, each part under its own licence. The Inter fonts
and the Lucide icons have theirs beside them, in packs/neutral. This file is written by
scripts/notices.mjs.`;
  const toolchain = readFileSync(join(repo, 'scripts/notices/toolchain.txt'), 'utf8');
  const parts = [intro, ...entries.map((e) => `${e.names.join('\n')}\n\n${e.body}`)];
  return [...parts, tidy(toolchain)].join(`\n\n${RULE}\n\n`) + '\n';
}

const now = notices();
if (process.argv.includes('--check')) {
  if (!existsSync(OUT) || readFileSync(OUT, 'utf8') !== now) {
    console.error('THIRD-PARTY-NOTICES.txt is out of date. Run: node scripts/notices.mjs');
    process.exit(1);
  }
  console.log('THIRD-PARTY-NOTICES.txt is up to date');
} else {
  writeFileSync(OUT, now);
  console.log(`Wrote THIRD-PARTY-NOTICES.txt (${Math.round(now.length / 1024)} KB)`);
}

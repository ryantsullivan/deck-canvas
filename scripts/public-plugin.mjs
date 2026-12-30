#!/usr/bin/env node
// @ts-check
/**
 * Makes the plugin as the public repository holds it, from an assembled and built plugin tree, and
 * searches it. It is for people who only use the plugin, so the tree has no source maps, evals or developer notes,
 * and its README has the public install address:
 *
 *   node scripts/public-plugin.mjs [--from out/plugin] [--out out/public]
 *
 * It fails when anything is found that must not be published: a name from the list (names.mjs), the
 * name or email of anyone who committed here, a link to a private conversation, a password or key, or a
 * file nobody expects. It also fails when it cannot search: no list of names, a shallow clone, or no
 * `gitleaks` on the PATH. It cannot read what a picture shows, so look at each new picture in its pull
 * request.
 */
import { execFileSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { checkTree } from './assemble-plugin.mjs';
import { findNames, listGiven, readNames } from './names.mjs';

const here = dirname(fileURLToPath(import.meta.url));

/** The public repository, as people type it to install the plugin. */
export const PUBLIC = 'ryantsullivan/deck-canvas-plugin';

/** Every file the public tree may hold. */
const EXPECTED = [
  /^\.claude-plugin\/(plugin|marketplace)\.json$/,
  /^(\.gitattributes|\.mcp\.json|README\.md|LICENSE|THIRD-PARTY-NOTICES\.txt|scripts\/deck-canvas-engine(\.exe)?)$/,
  /^(agents|skills)\/.+\.md$/,
  // The example pages that the recipes point to.
  /^skills\/deck-canvas\/pages\/[\w-]+\.html$/,
  /^hooks\/hooks\.json$/,
  /^assets\/.+\.(svg|png)$/,
  /^packs\/.+\.(json|md|txt|svg|ttf)$/,
  /^web\/(index\.html|theme-first\.js|assets\/[^/]+\.(js|css|wasm|woff2))$/,
  // The browser tab's icon, which the page's build names by its content.
  /^web\/assets\/icon-[\w-]+\.svg$/,
];

/**
 * A binary without the words of up to three letters that stand among bytes by chance. Those in a stretch
 * of eight readable signs or more stay, as do all longer words and every file that is text.
 * @param {string} text
 */
const readable = (text) =>
  text.includes('\0')
    ? text.replace(/[\x20-\x7e]+/g, (run) =>
        run.length < 8 ? run.replace(/(?<![a-z0-9])[a-z0-9]{1,3}(?![a-z0-9])/gi, ' ') : run,
      )
    : text;

/** What is private wherever it stands. */
const PRIVATE = [
  // Every page there is private to someone, so one is allowed only by adding it here.
  {
    what: 'a link to a private conversation',
    found: /claude\.ai\/(?!(?:install\.sh|download)\b)\w/i,
  },
  { what: 'an id of a private conversation', found: /\b(cmsg|cse|session)_0[A-Za-z0-9]{12}/ },
  // With a name after it. The engine holds the bare words, because it compiles TSX.
  { what: 'a source map', found: /[#@] sourceMappingURL=[\w./]/ },
];

/**
 * Whether `out` is a folder that may be emptied: outside the repo or under its out/, apart from
 * `from`, and not a clone. This only looks; it changes nothing.
 * @param {string} from
 * @param {string} out
 * @param {string} repo
 */
export function mayEmpty(from, out, repo) {
  /** @param {string} a @param {string} b */
  const holds = (a, b) => !/^\.\.([\\/]|$)/.test(relative(a, b)) && !isAbsolute(relative(a, b));
  const built = join(repo, 'out');
  const inRepo = holds(repo, out) && (!holds(built, out) || out === built);
  const apart = !holds(out, from) && !holds(from, out);
  return apart && !holds(out, repo) && !inRepo && !existsSync(join(out, '.git'));
}

/**
 * @param {string} from
 * @param {string} out
 */
export function makePublic(from, out) {
  if (!mayEmpty(from, out, resolve(here, '..'))) {
    throw new Error(
      `Refusing to write to ${out}: use a new folder under out/ or outside the repo.`,
    );
  }
  rmSync(out, { recursive: true, force: true });
  cpSync(from, out, {
    recursive: true,
    filter: (source) => {
      const rel = relative(from, source);
      return !/^(evals|\.git)(\/|$)/.test(rel) && !rel.endsWith('.map');
    },
  });
  for (const file of filesIn(out).filter((f) => /^web\/assets\/.+\.(js|css)$/.test(f))) {
    edit(out, file, (text) =>
      text.replace(/\n?(\/\/# sourceMappingURL=\S+|\/\*# sourceMappingURL=\S+ \*\/)\s*$/, '\n'),
    );
  }
  edit(out, '.claude-plugin/plugin.json', (text) => {
    const manifest = JSON.parse(text);
    manifest.repository = `https://github.com/${PUBLIC}`;
    return JSON.stringify(manifest, null, 2) + '\n';
  });
  edit(out, 'README.md', publicReadme);
  // These two files point at parts of the source, in one sentence each.
  edit(out, 'THIRD-PARTY-NOTICES.txt', (text) =>
    text.replace(/ This file is written by\s+scripts\/notices\.mjs\./, ''),
  );
  edit(out, 'packs/neutral/README.md', (text) =>
    text.replace(/ `docs\/PACKS\.md` describes\s+the files\./, ''),
  );
}

/**
 * The README for people who have the plugin and not its source.
 * @param {string} text
 */
export function publicReadme(text) {
  const readme = text
    .replace(/^## Develop\n[\s\S]*?(?=^## |(?![\s\S]))/m, '')
    .replace(/\bryantsullivan\/deck-canvas(?![\w-])/g, PUBLIC)
    .replace(
      /unzip the plugin from a\s+`Release` run and add that folder/,
      'copy this repository over and\nadd its folder',
    );
  if (/`Release` run/.test(readme)) {
    throw new Error(
      'README.md sends people to a Release run, which only the private repository has.',
    );
  }
  if (!readme.includes(`marketplace add ${PUBLIC}`)) {
    throw new Error('README.md does not say how to install from the public repository.');
  }
  return readme.trimEnd() + '\n';
}

/**
 * Everything in the tree that must not be published.
 * @param {string} out
 * @param {{ names: Set<string>, people: string[] }} lists
 * @returns {string[]}
 */
export function search(out, { names, people }) {
  const problems = checkTree(out, { requireBuilt: true });
  const persons = people.map(
    (p) => new RegExp(p.split(/\s+/).map(escape).join('[^A-Za-z0-9]{0,3}'), 'i'),
  );
  const files = filesIn(out);
  for (const file of files) {
    if (!EXPECTED.some((e) => e.test(file))) problems.push(`${file}: not a file we publish`);
    const bytes = readFileSync(join(out, file));
    const text = bytes.toString('latin1');
    // What a problem says must not repeat what was found: the log would then hold it.
    if (findNames(file, names).length) problems.push('A file path holds a listed name');
    if (!/\.(ttf|woff2)$/.test(file)) {
      const lines = findNames(readable(text), names, { code: file.endsWith('.js') });
      if (lines.length) problems.push(`${file}:${lines[0]}: holds a listed name`);
    }
    if (persons.some((p) => p.test(file))) {
      problems.push('A file path holds the name of someone who committed here');
    }
    if (persons.some((p) => p.test(text) || p.test(bytes.toString('utf8')))) {
      problems.push(`${file}: holds the name or email of someone who committed here`);
    }
    for (const { what, found } of PRIVATE) {
      if (found.test(text)) problems.push(`${file}: holds ${what}`);
    }
    if (file.endsWith('.png') && pngNotes(bytes)) {
      problems.push(`${file}: holds notes beside the picture; save it again without metadata`);
    }
    if (file.endsWith('.md')) {
      for (const [, link] of text.matchAll(/\]\((?![a-z]+:|#)([^)#\s]+)/g)) {
        const target = relative(out, resolve(out, dirname(file), link));
        if (!files.includes(target)) problems.push(`${file}: links to ${link}, which is not there`);
      }
    }
  }
  return problems;
}

/**
 * The full names and emails in this repository's history. GitHub's no-reply addresses, handles and
 * bots are public already.
 * @param {string} repo
 * @returns {string[]}
 */
export function peopleIn(repo) {
  /** @param {string[]} args */
  const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8' }).trim();
  if (git('rev-parse', '--is-shallow-repository') !== 'false') {
    throw new Error('This clone is shallow, so who to look for is not known. Fetch it whole.');
  }
  const format = '%an%n%ae%n%cn%n%ce%n%(trailers:key=Co-authored-by,valueonly)';
  const all = new Set(
    git('log', `--format=${format}`)
      .split('\n')
      .flatMap((l) => l.split(/[<>]/))
      .map((l) => l.trim()),
  );
  const people = [...all].filter((p) =>
    p.includes('@')
      ? !/noreply/i.test(p)
      : /\S\s+\S/.test(p) && !p.includes('[bot]') && !/^Claude\b/.test(p),
  );
  // A history that shows only handles has nobody to look for: the list then has to hold those names.
  if (people.length === 0 && !listGiven()) {
    throw new Error(
      'No names were found in the history to look for, and FORBIDDEN_TERMS is empty.',
    );
  }
  return people;
}

/**
 * Whether a PNG carries text or camera data, which can hold a name and may be compressed.
 * @param {Buffer} png
 */
export function pngNotes(png) {
  for (let at = 8; at + 8 <= png.length; at += 12 + png.readUInt32BE(at)) {
    if (/^([tzi]TXt|tEXt|eXIf)$/.test(png.toString('latin1', at + 4, at + 8))) return true;
  }
  return false;
}

/**
 * Looks for passwords and keys with gitleaks, which prints what it finds redacted and then fails. It
 * passes over pictures and compiled files, so the text inside those is searched from a copy.
 * @param {string} out
 */
export function searchSecrets(out) {
  const copy = mkdtempSync(join(tmpdir(), 'deck-secrets-'));
  try {
    // Numbered, so that no copy takes the place of another.
    for (const [n, file] of filesIn(out).entries()) {
      const text = readFileSync(join(out, file), 'latin1').match(/[\t\x20-\x7e]{6,}/g) ?? [];
      writeFileSync(join(copy, `${n}-${file.replace(/[^\w-]/g, '_')}.txt`), text.join('\n'));
    }
    const config = join(here, 'public/gitleaks.toml');
    execFileSync(
      'gitleaks',
      ['detect', '--no-git', '--redact', '--no-banner', '-v', '-c', config, '-s', copy],
      { stdio: 'inherit' },
    );
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
}

/** @param {string} s */
const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** @param {string} root */
const filesIn = (root) =>
  readdirSync(root, { recursive: true, encoding: 'utf8' })
    .filter((f) => !statSync(join(root, f)).isDirectory())
    .sort();

/**
 * @param {string} root
 * @param {string} file
 * @param {(text: string) => string} change
 */
function edit(root, file, change) {
  const path = join(root, file);
  writeFileSync(path, change(readFileSync(path, 'utf8')));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  /** @param {string} flag @param {string} or */
  const value = (flag, or) => {
    const i = process.argv.indexOf(flag);
    return resolve(i >= 0 ? (process.argv[i + 1] ?? or) : or);
  };
  const repo = resolve(here, '..');
  const from = value('--from', join(repo, 'out/plugin'));
  const out = value('--out', join(repo, 'out/public'));
  makePublic(from, out);
  const problems = search(out, { names: readNames(), people: peopleIn(repo) });
  if (problems.length > 0) {
    console.error(`Not ready to publish: ${problems.length} problem(s) in ${out}`);
    for (const problem of problems) console.error(`- ${problem}`);
    process.exit(1);
  }
  searchSecrets(out);
  console.log(`Searched ${filesIn(out).length} files. The public plugin is in ${out}`);
}

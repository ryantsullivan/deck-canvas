#!/usr/bin/env node
// @ts-check
/**
 * The dry run of the eval suite: everything about the cases that can be checked without a model.
 *
 *   node scripts/evals-check.mjs [--engine target/debug/deck-canvas-engine] [--case <name>]
 *
 * For each case it runs the scaffold in an empty workspace, opens every deck there with the real
 * engine, and grades the untouched workspace: a grader that passes before Claude does anything would
 * prove nothing, unless it guards something Claude must keep. Then it plays the case's
 * `solution.json`, a list of `[tool, arguments]` calls that solves it, against the engine, and every
 * grader that reads tool calls or files has to pass. Graders on the reply, `llm` graders and calls to
 * `Skill` and `Agent` need a model, so only their form is checked.
 */
import { execFileSync, spawn } from 'node:child_process';
import {
  existsSync,
  globSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const EVALS = join(REPO, 'evals');
const MCP = 'mcp__plugin_deck-canvas_engine__';
const BUILT_IN = ['Read', 'Glob', 'Grep', 'Write', 'Edit', 'Skill', 'Agent'];
const TYPES = ['regex', 'tool_used', 'tool_order', 'file_exists', 'llm'];

/** @typedef {{ tool: string, input: unknown }} Call */
/** @typedef {{ name: string, type: string, [key: string]: any }} Grader */

/** @param {string} flag */
function option(flag) {
  const i = process.argv.indexOf(flag);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

/**
 * The frontmatter of a case or grader file: one `key: value` a line, with quoted strings, numbers,
 * `[a, b]` lists and `{ key: value }` maps. The suite keeps to that much YAML.
 * @param {string} file
 * @returns {{ head: Record<string, any>, body: string }}
 */
function frontmatter(file) {
  const parts = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(readFileSync(file, 'utf8'));
  if (!parts) throw new Error(`${file}: no frontmatter`);
  /** @type {Record<string, any>} */
  const head = {};
  for (const line of parts[1].split('\n')) {
    const pair = /^(\w+): (.+)$/.exec(line);
    if (!pair) throw new Error(`${file}: cannot read the line "${line}"`);
    head[pair[1]] = value(pair[2]);
  }
  return { head, body: parts[2].trim() };
}

/**
 * @param {string} text
 * @returns {any}
 */
function value(text) {
  const t = text.trim();
  if (/^'.*'$/.test(t)) return t.slice(1, -1).replaceAll("''", "'");
  if (/^".*"$/.test(t)) return JSON.parse(t);
  if (/^-?\d+(\.\d+)?$/.test(t)) return Number(t);
  if (/^\[.*\]$/.test(t)) return t.slice(1, -1).split(',').map(value).filter(Boolean);
  if (/^\{.*\}$/.test(t)) {
    return Object.fromEntries(
      t
        .slice(1, -1)
        .split(',')
        .map((p) => {
          const [key, ...rest] = p.split(':');
          return [key.trim(), value(rest.join(':'))];
        }),
    );
  }
  return t;
}

/** The engine on a workspace, spoken to over MCP as Claude Code does. */
class Engine {
  /**
   * @param {string} binary
   * @param {string} root
   */
  constructor(binary, root) {
    this.child = spawn(binary, [], {
      env: { ...process.env, DECK_CANVAS_ROOT: root, DECK_CANVAS_PORT: '0' },
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    /** @type {Map<number, { resolve: (v: any) => void, reject: (e: Error) => void }>} */
    this.waiting = new Map();
    this.n = 0;
    let buffer = '';
    this.child.stdout.on('data', (chunk) => {
      buffer += chunk;
      for (let end = buffer.indexOf('\n'); end >= 0; end = buffer.indexOf('\n')) {
        const message = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        this.waiting.get(message.id)?.resolve(message.result);
        this.waiting.delete(message.id);
      }
    });
    this.gone = new Promise((done) => {
      const stop = () => {
        for (const w of this.waiting.values()) w.reject(new Error('the engine stopped'));
        this.waiting.clear();
        done(undefined);
      };
      this.child.on('exit', stop);
      this.child.on('error', stop);
    });
  }

  /**
   * @param {string} method
   * @param {unknown} params
   * @returns {Promise<any>}
   */
  ask(method, params) {
    const id = ++this.n;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    });
  }

  /**
   * @param {string} name
   * @param {unknown} args
   */
  async call(name, args) {
    const result = await this.ask('tools/call', { name, arguments: args });
    if (result.isError) throw new Error(`${name} failed: ${result.content[0].text}`);
    return result.structuredContent;
  }

  /** Close its input, which saves every open deck, and wait until it is gone. */
  async stop() {
    this.child.stdin.end();
    await this.gone;
  }
}

/**
 * Whether a grader passes on these calls and this workspace; null when only a model run can say.
 * @param {Grader} g
 * @param {Call[]} calls
 * @param {string} root
 * @param {Set<string>} before the files there before Claude started
 * @returns {boolean | null}
 */
function passes(g, calls, root, before) {
  /** @param {any} which @param {Call} call */
  const matches = (which, call) =>
    call.tool === (which.tool ?? which) &&
    (!which.input_match || new RegExp(which.input_match).test(JSON.stringify(call.input)));
  if (g.type === 'tool_used') {
    if (g.tool === 'Skill' || g.tool === 'Agent') return null;
    const n = calls.filter((c) => matches(g, c)).length;
    return n >= (g.min ?? 1) && n <= (g.max ?? Infinity);
  }
  if (g.type === 'tool_order') {
    const first = calls.findIndex((c) => matches(g.before, c));
    const then = calls.findIndex((c) => matches(g.after, c));
    return first >= 0 && then > first;
  }
  if (g.type === 'file_exists') {
    const found = globSync(g.path, { cwd: root }).some((f) => !before.has(f));
    return found === (g.exists ?? true);
  }
  if (g.type === 'regex' && (g.target?.source === 'file' || g.target === 'trace')) {
    let text = calls.map((c) => JSON.stringify({ name: c.tool, input: c.input })).join('\n');
    if (g.target !== 'trace') {
      const file = join(root, g.target.path);
      if (!existsSync(file)) return false;
      text = readFileSync(file, 'utf8');
    }
    return new RegExp(g.pattern, g.flags).test(text) !== (g.match === 'not_contains');
  }
  return null;
}

/** Whether a grader guards something, and so passes while nothing has been done. @param {Grader} g */
const guards = (g) =>
  /^(keeps|leaves|changes-no|edits-no|builds-no|loads-no|invents-no|does-not|draws-no|accepts-no)/.test(
    g.name,
  );

/**
 * @param {string} name
 * @param {string} binary
 * @returns {Promise<string[]>} the problems found
 */
async function check(name, binary) {
  const dir = join(EVALS, name);
  /** @type {string[]} */
  const problems = [];
  const prompt = frontmatter(join(dir, 'prompt.md'));
  if (!prompt.body) problems.push('the prompt is empty');
  const graders = readdirSync(join(dir, 'graders')).map((file) => {
    const { head, body } = frontmatter(join(dir, 'graders', file));
    return /** @type {Grader} */ ({ ...head, name: file.replace(/\.md$/, ''), criteria: body });
  });

  const root = mkdtempSync(join(tmpdir(), 'deck-eval-'));
  /** @type {Engine | undefined} */
  let engine;
  try {
    const script = join(dir, 'fixture.sh');
    if (existsSync(join(dir, 'case.yaml'))) {
      execFileSync('bash', [script], { cwd: root, env: { PATH: process.env.PATH, HOME: root } });
    }
    const before = new Set(globSync('**/*', { cwd: root }));

    engine = new Engine(binary, root);
    await engine.ask('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'evals-check', version: '0' },
    });
    const { tools } = await engine.ask('tools/list', {});
    const known = [...BUILT_IN, ...tools.map((/** @type {any} */ t) => MCP + t.name)];
    for (const { type, tool, before, after, pattern, input_match, ...g } of graders) {
      if (!TYPES.includes(type)) problems.push(`${g.name}: no grader type "${type}"`);
      for (const t of [tool, before, after].flat()) {
        if (t !== undefined && !known.includes(t.tool ?? t)) {
          problems.push(`${g.name}: there is no tool ${t.tool ?? t}`);
        }
      }
      if (type === 'llm' && !/PASS[\s\S]*FAIL/.test(g.criteria)) {
        problems.push(`${g.name}: the rubric needs a PASS and a FAIL condition`);
      }
      for (const p of [pattern, input_match]) if (p !== undefined) new RegExp(p);
    }

    const { decks } = await engine.call('list_decks', {});
    for (const path of decks) {
      const outline = await engine.call('read_deck', { path });
      const bad = outline.slides.filter((/** @type {any} */ s) => s.problems || s.missing);
      if (bad.length > 0) problems.push(`${path} opens with problems: ${JSON.stringify(bad)}`);
    }
    for (const g of graders) {
      const now = passes(g, [], root, before);
      if (now === true && !guards(g)) problems.push(`${g.name}: passes before anything is done`);
      if (now === false && guards(g)) problems.push(`${g.name}: a guard that fails at the start`);
    }

    const solution = join(dir, 'solution.json');
    if (!existsSync(solution)) return problems;
    /** @type {Call[]} */
    const calls = [];
    let cover = '';
    for (const [tool, given] of JSON.parse(readFileSync(solution, 'utf8'))) {
      // `$cover` is the cover slide that new_deck made, whose id is random.
      const input = JSON.parse(JSON.stringify(given).replaceAll('$cover', cover));
      const own = tool.startsWith('=');
      calls.push({ tool: own ? tool.slice(1) : MCP + tool, input });
      // A solution writes its own files, as Claude's Write tool would.
      if (tool === '=Write') {
        mkdirSync(dirname(join(root, input.file_path)), { recursive: true });
        writeFileSync(join(root, input.file_path), input.content);
      }
      if (own) continue;
      const out = await engine.call(tool, input);
      if (tool === 'new_deck') cover = out.slides[0].id;
      if (tool === 'check' && out.errors > 0) {
        problems.push(`the solution leaves errors: ${JSON.stringify(out.findings)}`);
      }
    }
    await engine.stop();
    for (const g of graders) {
      if (passes(g, calls, root, before) === false) {
        problems.push(`${g.name}: fails on the solution`);
      }
    }
  } catch (error) {
    problems.push(error instanceof Error ? error.message : String(error));
  } finally {
    await engine?.stop();
    rmSync(root, { recursive: true, force: true });
  }
  return problems;
}

const only = option('--case');
const binary = resolve(option('--engine') ?? join(REPO, 'target/debug/deck-canvas-engine'));
const names = readdirSync(EVALS).filter(
  (n) =>
    (!only || n === only) &&
    statSync(join(EVALS, n)).isDirectory() &&
    existsSync(join(EVALS, n, 'prompt.md')),
);
if (names.length === 0) throw new Error('no eval cases found');
const results = await Promise.all(names.map((name) => check(name, binary)));
let failed = 0;
names.forEach((name, i) => {
  console.log(`${results[i].length ? '✗' : '✓'} ${name}`);
  for (const problem of results[i]) console.log(`    ${problem}`);
  failed += results[i].length;
});
process.exit(failed ? 1 : 0);

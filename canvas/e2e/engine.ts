// A real deck-canvas engine for end-to-end tests: started over stdio the way Claude Code starts it,
// on a copy of a deck in a fresh project folder, serving the built page from canvas/dist.
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { once } from 'node:events';
import { cpSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '../..');

export class Engine {
  private next = 1;
  private waiting = new Map<
    number,
    { resolve: (v: unknown) => void; reject: (e: Error) => void }
  >();
  private failed: Error | null = null;

  private constructor(
    readonly root: string,
    private readonly child: ChildProcessWithoutNullStreams,
  ) {
    createInterface({ input: child.stdout }).on('line', (line) => {
      const message = JSON.parse(line) as { id?: number; result?: unknown };
      if (message.id !== undefined) this.waiting.get(message.id)?.resolve(message.result);
    });
    // A binary that is missing or stops fails every request at once instead of hanging the test.
    const fail = (e: Error) => {
      this.failed = e;
      for (const w of this.waiting.values()) w.reject(e);
      this.waiting.clear();
    };
    child.on('error', (e) => fail(new Error(`The engine could not start: ${e.message}`)));
    child.on('exit', (code, signal) => {
      fail(new Error(`The engine stopped (${signal ?? code}).`));
      // Otherwise a test whose engine is gone only sees a page that is offline.
      if (!child.killed) console.error(`The engine stopped by itself (${signal ?? code}).`);
    });
  }

  /** Start an engine on a project holding a copy of `deck` (a folder under the repo). */
  static async start(
    deck = 'examples/sample.deck',
    as = 'sample.deck',
    settings: Record<string, string> = {},
  ): Promise<Engine> {
    const root = mkdtempSync(join(tmpdir(), 'deck-e2e-'));
    cpSync(join(repo, deck), join(root, as), { recursive: true });
    return Engine.in(root, settings);
  }

  /** Start an engine on a project folder that is there already, such as one whose engine stopped. */
  static async in(root: string, settings: Record<string, string> = {}): Promise<Engine> {
    // `cargo build -p deck-canvas` builds this binary (`[[bin]]` in crates/deck-canvas).
    const binary = process.env.DECK_CANVAS_ENGINE ?? join(repo, 'target/debug/deck-canvas-engine');
    const child = spawn(binary, [], {
      env: {
        ...process.env,
        DECK_CANVAS_ROOT: root,
        DECK_CANVAS_WEB: join(repo, 'canvas/dist'),
        DECK_CANVAS_PORT: '0',
        // Where the engine keeps its page between runs.
        XDG_STATE_HOME: join(root, 'state'),
        ...settings,
      },
    });
    child.stderr.on('data', () => {});
    const engine = new Engine(root, child);
    await engine.request('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'e2e', version: '0' },
    });
    return engine;
  }

  request(method: string, params: object): Promise<unknown> {
    const id = this.next++;
    if (this.failed) return Promise.reject(this.failed);
    const done = new Promise((resolve, reject) => this.waiting.set(id, { resolve, reject }));
    this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
    return done;
  }

  /** Call one tool and return its structured result. */
  async tool<T = Record<string, unknown>>(name: string, args: object): Promise<T> {
    // Tests look into slides as data; Claude reads their HTML.
    const more =
      name === 'read_slide' ? { data: true } : name === 'read_deck' ? { elements: true } : {};
    const result = (await this.request('tools/call', {
      name,
      arguments: { ...more, ...args },
    })) as {
      isError?: boolean;
      structuredContent?: T;
      content?: { text: string }[];
    };
    if (result.isError) throw new Error(result.content?.[0]?.text ?? `${name} failed`);
    return result.structuredContent as T;
  }

  /** Stop the engine as a crash would, keeping the project folder. */
  crash() {
    this.child.kill('SIGKILL');
  }

  /** Stop the engine, which saves what it still holds, keeping the project folder. */
  async end() {
    if (this.child.exitCode === null && this.child.signalCode === null) {
      const gone = once(this.child, 'exit');
      this.child.kill();
      await gone;
    }
  }

  /** Stop the engine, then remove its folder. */
  async stop() {
    await this.end();
    rmSync(this.root, { recursive: true, force: true });
  }
}

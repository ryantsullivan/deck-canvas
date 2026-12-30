# deck-canvas

A live slide editor packaged as a Claude Code plugin. One local process, the shared canvas engine
(Rust, from canvas-design) linked with the deck module, is both the stdio MCP server and the web
canvas on 127.0.0.1. Every deck stays a folder of small JSON and Markdown files in the repo, and every
export is a native, editable PowerPoint file.

## Layout

- `crates/deck-model`: the slide model, its files, the light text markup and the layout engine. Pure
  Rust with no I/O or async, so it also builds to WebAssembly for the canvas.
- `crates/deck-export`: the exporters: `.pptx` (our own OOXML writer from a pack's template), PDF,
  HTML and PNG.
- `crates/deck-canvas`: the deck module for the engine (MCP tools, persistence, embeds) and the
  `deck-canvas` binary.
- `crates/deck-wasm`: the deck model and SVG renderer as WebAssembly for the page.
- `canvas/`: the canvas page (React, Yjs, `@canvas/design`). `pnpm canvas` builds the WebAssembly and
  the page into `canvas/dist`; `pnpm check` type-checks it; `pnpm test:e2e` drives it against a real
  engine (`cargo build -p deck-canvas` first; locally set `PW_CHROMIUM_PATH=/opt/pw-browsers/chromium`
  and never run `playwright install`).
- `vendor/canvas-design`: the shared design system and engine, vendored from the public repo
  `ryantsullivan/canvas-design-system` with `node scripts/design-sync.mjs <tag-or-commit>`. Never edit it here; change it there and sync again.
- `site/site.json`: what the documentation site shows about deck-canvas. Its `feature` names are headings of `README.md`,
  and its pictures are in `assets/readme/`.
- Plugin files at the root: `.claude-plugin/`, `.mcp.json`, `skills/`, `agents/`, `hooks/`, `evals/`.
- `docs/SLIDES.md` lists what a slide file can hold; `docs/PARITY.md` is the definition of done; `docs/DECISIONS.md` logs defaults chosen without asking;
  `docs/ARCHITECTURE.md` explains how the parts fit; `docs/UX-REVIEW.md` holds the latest interface review.

## Rules

- Linux and Windows, 64-bit x86. The release binaries (static `x86_64-unknown-linux-musl`, and
  `x86_64-pc-windows-gnu` with the same name and `.exe`) ship in `scripts/`,
  never in a top-level `bin/` and never through Git LFS. Nothing is fetched at run time.
- Pure Rust dependencies for the engine; pure JavaScript (or WebAssembly) for the canvas.
- Run `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` before pushing.
- When a PR completes a line of `docs/PARITY.md`, tick it in the same PR.
- A change to what a user sees or does updates `README.md` in the same PR. If a screen in its pictures
  changed, run `pnpm readme:pictures` (locally with `PW_CHROMIUM_PATH=/opt/pw-browsers/chromium`), look
  at every new picture, and commit those that changed. The README ships with the plugin, so write it for
  someone who cannot see this repo, and put anything else between `source-only` marks. Its
  sections and headings are those of `docs/README-TEMPLATE.md` in canvas-design, the same for every canvas.
- Name every branch `work/<topic>`: GitHub refuses any other name. Keep PRs small (under about 800 lines where you can). Squash-merge your own PR once CI is green and
  a `/code-review` pass has no open findings.
- GitHub's checks are free here but slow. Test locally and push in groups. When the work and its review are done, bring
  main into the branch once, push, and give the PR the `ready to merge` label: only then do the slow checks
  run. Merge when the "Ready to merge" check passes on the newest commit; it is red until then. After a check
  that failed by chance, re-run only the failed jobs. `docs/ARCHITECTURE.md` has the details.
- Write user-facing copy in plain, calm sentences, in sentence case; no exclamation marks in the UI.
- Keep to made-up names: no real company, client or person anywhere (code, comments, docs, tests, fixtures,
  evals, commit messages, branch names, PR text). Say "your organization", use a made-up company in examples,
  and use `*.example` hosts in tests. CI's `names` job checks this.

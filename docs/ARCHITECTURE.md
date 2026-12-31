# Architecture

deck-canvas is one process: the shared canvas engine from canvas-design (see
`vendor/canvas-design/engine/ARCHITECTURE.md`) linked with the deck module. Claude Code starts it over
stdio from `.mcp.json`; it also serves the canvas on 127.0.0.1, where a cloud dev environment can
forward the port to the browser.

```
 Claude's tools ─┐                       ┌─ canvas (SVG in React, Yjs)
                 ├─ live deck (yrs) ─ layout ─ scene ─┼─ look (PNG, resvg)
 disk, git pull ─┘                       ├─ .pptx (our OOXML writer)
                                         ├─ PDF (vector) and HTML
                                         └─ embeds for other canvases
```

## The parts

- **Slide model** (`deck-model`). A deck is a folder: `deck.json` (title, pack, slide order, mode),
  `slides/<id>.html` (one per slide, elements with stable ids), `notes/<id>.md`, `comments.json`,
  `suggestions.json`, an optional `facts.json`, and a git-ignored `build/` for exports. In memory a slide
  is a tree of elements, whose text uses a light markup: `**semibold**`, `[[accent phrase]]`, lines
  starting `- ` for bullets.
- **Slide files** (`deck-model/src/web`). `file.rs` reads a slide's HTML into that tree and writes it back;
  [SLIDES.md](SLIDES.md) lists what the format holds. `css.rs` reads its rules, `house.css` and `house.rs`
  the house style, whose colors and sizes come from the pack. An unchanged file is never written again.
  Slides that an older version saved as JSON are read once and written as HTML (`store.rs`).
- **Live deck.** One yrs document per open deck, shared by the tools and every page. Each slide is a
  map in it, so a page's edit and a tool's edit to different slides never collide, and saving writes
  only the slides that changed. The engine's file watcher merges Claude's own Edit tool changes
  and git pulls.
- **Layout** (`deck-model`). A slide with a layout of the pack has its elements in that layout's zones
  (`layout.rs`). One without is laid out as rows, columns, grids and tables (`web/flow.rs`, on Taffy, and
  `web/table.rs`), and a part that was dragged away is drawn at its own place while its room stays
  (`web/scene.rs`). Both shape and measure
  every line of text with rustybuzz on the pack's fonts. The output is a positioned **scene**: boxes,
  lines of text with their glyph runs, shapes and charts. The same crate builds to WebAssembly, so
  the browser runs exactly the layout that check and export use.
- **Renderers.** Every surface draws the one scene: SVG in the canvas, PNG through resvg for `look`,
  vector PDF, a single-file HTML deck, and the `.pptx` writer (`deck-export`), which maps each scene
  element to its PowerPoint object starting from the pack's `template.pptx`.
- **In the page** (`deck-wasm`). The deck model and the SVG renderer built to WebAssembly, behind
  one JSON call (`needs`, `render`, `review`, `settle`) over plain memory, with no bindings generator, so the canvas lays
  out and draws a slide with the code the tools and exports use. The page fetches the CSVs and
  drawing modules a slide reads from `GET /api/deck/source`, which reads them the way the tools do
  and only from inside the deck folder. Live blocks of other canvases come from the engine's
  `GET /api/embed` (`canvas/src/blocks.ts`), which names the documents each was drawn from; the page
  listens to those and draws the block again when one changes.
- **Canvas page** (`canvas/`). React on `@canvas/design`, with a Y.Doc synced over the engine's
  WebSocket. It reads the root maps into slides, draws each with `deck-wasm`, and shows the
  filmstrip, the current slide and the connection state; the engine serves the build from the
  plugin's `web/` folder. The person's edits (`canvas/src/edit.ts`) write whole top-level elements
  into the same maps in one transaction with the `person` origin, and the page shares its selection
  in its awareness state for `get_selection`. Comments (`canvas/src/threads.ts`) are threads in the
  shape of `comments.json`, one key per comment so simultaneous replies both land; the engine saves
  them and hands the ones addressed to Claude to `get_feedback` and `await_requests`, and Claude's
  replies arrive the same way. Suggestions are reviewed and settled in `deck-wasm` (`review`,
  `settle`) with the same `suggestions::resolve` as the `resolve_suggestion` tool, so a change
  taken on the page and one taken by Claude come to the same deck.
- **Speed.** A slide that did not change is the same object from one read of the deck to the next, so a
  row of the filmstrip is drawn again only when its slide changes. The small pictures are drawn as they
  come into view, a few in a frame, and the rest while the page is idle (`canvas/src/turns.ts`).
  `canvas/e2e/speed.spec.ts` holds the page to its speed targets on 120 slides.
- **Claude's tools.** `page.rs` writes and changes a slide by its HTML and refuses what a slide cannot
  hold, `arrange.rs` moves and orders parts, `undo.rs` takes back Claude's own last change, and
  `draw_page` in `module.rs` makes the picture that comes with an answer.
- **Undo** (`canvas/src/history.ts`). Each of the person's edits is one transaction through `person()`
  and one step. A step keeps the values it replaced and wrote, not Yjs history, so it outlives a
  reconnect, and undoing it merges with whatever changed since instead of taking it away.
- **Actions** (`canvas/src/commands.ts`). Every action is one entry with a name and a key; the command
  menu lists them and one handler runs the keys.
- **Icons.** `icons.rs` holds Lucide's icons, each as one path that `scripts/icons.mjs` writes out from
  the version the design system pins. An icon is drawn in one colour and exports as one native shape
  that PowerPoint can recolour and connectors can join.
- **Pictures.** An image names a PNG, JPEG, GIF, WebP or SVG in the deck folder. The layout only needs
  its size, which `picture.rs` reads from the file's first bytes; each renderer is given the bytes, or
  for the page an address under `/api/deck/asset`, as `Media`. PowerPoint gets every picture once, and
  an SVG as its vectors with a PNG beside it for older versions.
- **Tables, groups and connectors.** A table's columns take their width from its content and its rows
  their height from their text (`table.rs`), so it ends where its rows end; it is a native table in
  PowerPoint. A group's children keep boxes of their own, and the group's place is where the bounds of
  those boxes go. A connector has no place: it is drawn from the boxes of what it joins
  (`connector.rs`), and in PowerPoint it is glued to those shapes.
- **Hooks** (`hooks/`, `crates/deck-canvas/src/hooks.rs`). Claude Code runs the engine itself with
  `hook <event>`, since Windows has no `sh`: the session start says when the build is incomplete, each prompt announces canvas
  requests this session has not heard of (kept in `.deck-canvas/announced.json`), and a Write or Edit
  inside a deck folder is answered with what check finds on the slides that read the file.
- **Listening** (`listen.rs`, `posted.rs`). The `listen` hook runs in the background (`asyncRewake`) and
  exits with code 2 to wake Claude when a request arrives, also when the session is idle. The engine
  writes the requests made in its own page to `.deck-canvas/posted/<claude>.json`, less those a tool
  has given out, where `<claude>` is the Claude process that both serve
  (`process.rs`, for Linux and Windows). `listeners/<claude>.json` says
  who listens and what Claude was woken for, so no request wakes it twice.
- **Brand packs.** A pack folder supplies everything visual: `pack.json`, `tokens.json`,
  `template.pptx`, fonts, icons, layouts, `rules.json` and `reviewer.md`. The neutral pack ships in
  the plugin; other packs come from separately installed kit plugins. The code never names a brand.

## Embeds

A slide's `embed` element stores an engine `EmbedRef` (`kind`, `src`, `view`), and the scene carries
it as an `embed` item. The renderers in `deck-export` never fetch anything: whoever draws a slide
asks the engine for each embed at the element's size (`Engine::embed`) and passes the answers in
as blocks, keyed by item id. The SVG renderer never places a block as it arrives: `embed::clean`
parses it and writes back only SVG drawing elements and attributes from an allowlist, with ids
scoped to the item and references kept inside the block (no scripts, handlers, styles, foreign
HTML or outside loads). The block's own size maps onto the frame, clipped to it. When a block is
refused, and when there is no block, the renderer draws a quiet placeholder that names the file, and the
reference stays in the slide. The canvas redraws a block when a document in the answer's `live`
list changes.

In a `.pptx`, a block whose answer has `rows` is a native chart (of the kind in `chart`) or a native
table, and any other a picture (`blocks.rs`). Numbers in a table are written plainly, so a block sends
text where it wants commas or a unit. A chart that comes as `nativeChart` brings its own heading, units,
labels and source, which the native chart shows; it stays a picture when it says anything this version
cannot draw, such as units on a scatter. Its `<p:cNvPr>` carries the reference in an extension
(`urn:canvas-design:embed:1`), which PowerPoint keeps, so an import can make it live again. A block
nobody could draw is a placeholder with the same reference.

The deck module also answers embeds for other canvases: `view` is a slide id (none means the first
slide shown), and the answer is that slide drawn as SVG at 16:9, centred in the frame, with the
deck's document in `live`. Blocks inside an embedded slide stay placeholders, so two canvases can
never draw each other in a loop. `embed_views` lists the slides, numbered, for a picker.

## Diagrams

A `diagram` element names a drawing module, `diagrams/<module>.jsx` in the deck folder, and
optionally a CSV of rows. The module is a React component that returns one `<svg>`, but nothing runs
it: `deck_model::diagram` reads the returned JSX as data and checks it against the contract before
anything shows. Every child of the `<svg>` is a part, a `<g>` with an `id` and an `anchor` name that
comments attach to; shapes are the forms with a DrawingML twin (rect, ellipse, circle, line,
polyline, polygon, and paths of `M L H V C Q Z`); colours are `tokens.<name>`; every `<text>` has a
literal id so a label is rewritten by id (`diagram::set_label`) without touching the rest of the
file; values are literals, `const` names, `rows[r][c]` and arithmetic. A problem names its line and
the nearest allowed form, and a module with problems draws as a placeholder that says why.

Layout reads the module through `layout::Sources` (the same reader that loads chart CSVs), scales the
viewBox into the element's box, centred, and notes labels that would draw under 9 pt. The SVG
renderer writes each part as a group with `data-anchor`, each label with its id, and arrowheads as
small triangles, so PNG, PDF and HTML show the same drawing. The `.pptx` writer
(`deck-export/src/pptx_diagram.rs`) writes the same nodes as native shapes: the diagram as one group,
each part a group named by its anchor, rects and ellipses as preset shapes, lines and paths as custom
geometry with arrowheads as line ends, and labels as text boxes.

Claude writes modules with `draw` and changes them with `edit_drawing`, by label id or by quoted
code edits. Both check the result first: a module that fails changes nothing on the slide and is kept
as a draft in the project's git-ignored `.deck-canvas/drafts/<deck>/<slide>/<element>.jsx`, so the
fix is an edit of the draft (`draft: true`) rather than a redraw. A module that passes is written to
`diagrams/` (named `<slide>-<element>` unless Claude names it; one module draws one diagram) and its
draft dropped. Modules live on disk, not in the live document, like a chart's CSV; each tool write
sets the element's `rev` to a hash of the module, so open pages know to draw it again.

## Suggestions

Once a slide has content, Claude's changes arrive as suggestions (`deck_model::suggestions`), kept in
`suggestions.json` beside `comments.json`. A suggestion holds the slide as it was and as Claude
proposes it, or the slide order before and after; its changes are what differs, keyed so each is
taken or left on its own (`element:<id>`, `layout`, `arrange`, `props`, `slide`, `order`), each with
a one-line reason. A change is accepted only while the deck still holds what the suggestion was made
against, so an edit the person made since is never overwritten; `stale` lists the changes that can
no longer go in, with why.

How a write lands is decided in `crates/deck-canvas/src/suggest.rs`. In the deck's `auto` mode, a
new slide, a slide with only its title and placeholders, and the slide order are written directly
while the deck is a draft; any other change, and every change once the deck is in review, is a
suggestion that needs a `reason`. The `suggest` and `direct` modes override that, and a write can
ask for either with `mode`, except that `direct` is refused in suggest mode and in review. Claude's
next edit to a slide it already has a suggestion on stacks onto that suggestion, with its own reason
per change; a slide Claude suggested adding is named by its id until it is accepted. `batch` groups
the suggestions of one deck-wide request so `resolve_suggestion` takes or leaves them together.
Notes, skipping, diagram modules and the storyline stay direct (the storyline is refused while the
deck takes suggestions), and a deck with open suggestions cannot be approved.

## Versions

Every read and write report gives a slide's `version`, 12 hex digits of a hash of its file
(`deck_model::versions`). `build_slide`, `edit_slide` and `set_data` take it back as `based_on`.
When the slide changed since, the write is made against that version, which the module keeps for
the last 512 slides Claude saw, and rebased: the keys it changes are copied onto the slide as it is
now, unless the person changed one of the same keys differently, and then the write is refused
with what they changed. A full `build_slide` replacement is refused when the person changed
anything since. A version of the slide as the person has it also counts while Claude's own
suggestion for it is pending, and every slide mapped forward is checked whole before it lands. Without `based_on` a write applies to the slide as it is now. `reorder_slides` needs no
version, since it lists every slide and is refused when the list no longer matches.

## Input files

`deck-inputs` reads the files a deck is built from, from their bytes and with no I/O of its own:
`package` opens an Office file (a ZIP of XML parts) with limits on what it may unpack to, `workbook`
reads Excel sheets into `sheet::Sheet`, and `format` says from a cell's number format whether its
number is a date, a percentage or a count. `document` and `slides` read Word and PowerPoint files into
an `outline::Outline`: Markdown blocks, with every table, chart (`chart`) and picture under a name of
its own, such as `table-1`, that both tools take as `item`. `read_input` shows Claude a file; `bring_input` writes a
range of it to the deck's `data/` as CSV, or a picture to `assets/`, so a chart holds the sheet's own
numbers. Input files stay where they are and are never changed.

## Tweaks

A tweak is a knob (slider, toggle or choice) kept in `deck.json` under `tweaks` and modelled in
`deck_model::tweaks`. Each binding picks slides, elements (by id, zone or type) and one property
from a short list the layout reads (`layout`, the box sides, `build`, and the style's `size`,
`color`, `fill`, `line` and `align`). `add_tweak` stores a knob and reads where it stands from the
deck, changing no slide; `set_tweak` moves it, and the whole move lands one way: directly, or, when
any slide it reaches takes suggestions, as suggestions on every slide in one batch named after the
knob, checked before anything is written. A suggested move starts from Claude's pending proposals,
so moving a knob back takes its suggestions back. Tools report a knob's value as read from the deck,
so an edit made another way never leaves a knob showing a value the slides lost. The canvas moves knobs with the same module, built
to WebAssembly. The tweaks stay in `deck.json` as written until they are changed, so a hand edit this
version cannot read is reported and kept.

## Claude at work, and taking its changes back

Every tool call runs through `DeckModule::shown` (`crates/deck-canvas/src/activity.rs`). It sets the
engine's own awareness state on the live document (a status line, the slide, the elements), which
every page draws as an outline, a mark in the filmstrip and one line in the status bar, and says
aloud. It also gathers what each transaction of the call changed into one step, kept in memory; the
`claude` map of the live document says how many steps there are. A page takes the last step from
`POST /api/deck/undo-claude` and writes the old values as an edit of the person's.

A drawing module is a file beside the deck, outside the live document. Each text of one that is
replaced or written is kept in the git-ignored `.deck-canvas/drawings/`, by its hash, which is the
element's `rev`. An undo that takes an element from one `rev` to another first asks
`POST /api/deck/drawing` to put that text back, and changes nothing if the module changed since. A diagram that
shares its module with a copy gets one of its own then. Once the document names it, the page tells the
same route, and Claude's earlier steps follow.

## What the canvas page shares

The page and the engine meet in the deck's live document: seven root maps (`deck`, `slides`,
`elements`, `notes`, `threads`, `comments`, `suggestions`) of JSON strings, described in `crates/deck-canvas/src/live.rs`. Besides
the document, each page sets its awareness state, which the engine reads for `get_selection`:

```json
{ "selection": { "slide": "s-1", "elements": ["e-2"], "quote": "nine days", "at": 1766300000000 } }
```

`at` is when the person made the selection, in milliseconds since 1970; the newest across open decks
wins. Comment threads the page writes follow `deck_model::comments::Thread`, with the thread's own
fields in `threads` and each comment, with its place `n`, under `<thread>/<comment>` in `comments`;
Ask AI sets `toClaude` on the first comment.

## Shipping

The plugin bundles the engine binary built with only the deck module, at
`scripts/deck-canvas-engine`. The release workflow (`release.yml`, whose build is `package.yml`) builds it static for `x86_64-unknown-linux-musl`,
builds the canvas, assembles the plugin tree, installs it and runs what was installed. A second plugin with a
compatible engine shares this one's port (the engine's hub), each canvas with its own page: the
deck's is at `/k/deck/`, so it is built with relative addresses. On a version mismatch each runs on
a port of its own. `scripts/design-sync.mjs <tag>` vendors canvas-design, and canvas-design's release
script opens that update in every canvas plugin at once.

A release goes to the `release` branch of this repository, which holds only the built plugin and shares no
history with main. `scripts/public-plugin.mjs` makes that tree from the assembled one (no source maps, evals
or developer notes) and searches it for listed names, the names and emails of people who committed here,
links to private conversations, passwords and keys, and files nobody expects. It stops the release when it
finds one or cannot search. No search reads what a picture shows, so look at each new picture in its pull
request. `scripts/public-push.mjs` then adds the tree to the branch as one commit named after the version. It
stops when that version is not newer, or when the README still says that nothing is released.

The Release job also stops when the plugin changed after the README was last held against it. Before a release, run
`node vendor/canvas-design/plugin/readme.mjs .`, correct what no longer fits, and commit the note it asks for in
`docs/readme-review.json`.

It stops too when a security notice is out for a crate or npm package that is built in (`scripts/advisories.mjs`). Update
that package, or say in the script why the notice does not matter here.

The version is `major.minor` from `.claude-plugin/plugin.json` with the number of the Release run, so each run
gives a higher one. When `major` or `minor` changes, it may only go up.

People install from [canvas-suite](https://github.com/ryantsullivan/canvas-suite), a marketplace that lists
every canvas plugin and points at the `release` branch of each. This repository has no marketplace of its
own. The assembled tree does: `scripts/assemble-plugin.mjs` writes one that lists only the tree, so that
`scripts/release-check.mjs` can install it.

The repository's rules must let the Release workflow create and update `release`:

- The ruleset "Only work branches" refuses every branch but main and `work/`. It needs `refs/heads/release`
  among the branches it leaves out.
- A ruleset for `refs/heads/release` alone should then refuse deleting it and force pushes. The workflow
  does neither.
- "Freeze every tag" stays as it is, since a release makes no tag.

## Checks on GitHub

`ci.yml` runs only the names check on each push to a pull request. The slow checks (Rust, the page in a
browser, the static engine, the PowerPoint files, and the plugin on Linux and Windows) wait for the
`ready to merge` label, and do not start while main has commits that the branch lacks. The last job, "Ready
to merge", fails until everything the version needs has passed, so it is red on work in progress.

`scripts/ci-plan.mjs` decides what a version needs. It hashes the files that can change a check's result, and
a check that passes leaves a small artifact with that hash in its name for 14 days. A later run with the same
hash, in a pull request or on main, does not repeat the check. So a change to `docs/` runs no slow check, and
main runs none after a merge of a branch that was up to date, except to leave the compiled crates of a new
`Cargo.lock` where the next pull requests find them. The plugin is built only for a pull request that changes
its packaging. A new kind of file counts for every check until it is listed as harmless in that script; list one only when the check passes with the file deleted.

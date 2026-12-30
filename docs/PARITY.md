# Parity checklist

deck-canvas is done when every line below is checked. Claude's own slides are the minimum bar: every
thing they do is a line here, and our own additions (native charts and shapes in PowerPoint, fit
checks on real fonts, git as the history) are lines too. Each line names the automated check that proves
it: a Rust test (`rust:`), a Vitest test (`unit:`), a Playwright test (`e2e:`), an eval (`eval:`) or a
CI step (`ci:`). An eval counts when its scripted run, the tool calls that solve it, passes on the real
engine in CI. That proves the tools and the graders, not how a model behaves: no model has been scored
yet, and the Evals workflow does that by hand. A line is checked only when its check exists and passes
on `main`.

This list covers the first round and says what must keep working. What is built later adds its lines here.

Status: `[ ]` not started · `[~]` in progress · `[x]` done and checked on `main`.

## 0. Foundations (phase 0)

| ID  | Feature                                                                                            | Check                                     | Status |
| --- | -------------------------------------------------------------------------------------------------- | ----------------------------------------- | ------ |
| Z1  | The engine is one file for Linux (static, musl) and one for Windows, with no runtime dependencies  | ci: `engine` job; release: both checks    | [x]    |
| Z2  | It starts with networking switched off and serves the canvas on a local port                       | ci: `engine` job, offline `--self-check`  | [x]    |
| Z3  | A slide with a native chart, exported from our own scene, opens without repair                     | ci: `fidelity` job (schema + LibreOffice) | [x]    |
| Z4  | Kit plugins installed beside deck-canvas are found at start-up; a kit path setting is the fallback | rust: `packs.rs` discovery                | [x]    |

## 1. Files and format

| ID  | Feature                                                                                        | Check                                                       | Status |
| --- | ---------------------------------------------------------------------------------------------- | ----------------------------------------------------------- | ------ |
| F1  | A deck is a folder: `deck.json`, one HTML file per slide, one notes file per slide             | rust: `model.rs` round trip                                 | [x]    |
| F2  | Every element has a stable id; ids survive restyling, reordering and reload                    | rust: `tests/files.rs` ids                                  | [x]    |
| F3  | Writing a deck is byte-stable: an unchanged slide is never rewritten                           | rust: `store.rs` round trips                                | [x]    |
| F4  | Editing one slide leaves every other slide file byte-identical                                 | rust: `store.rs` one slide                                  | [x]    |
| F5  | Text uses the light markup (`**semibold**`, `[[accent]]`, `- ` bullets)                        | rust: `markup.rs`                                           | [x]    |
| F6  | Comments and suggestions are one file each, beside the slides                                  | rust: `store.rs` comments                                   | [x]    |
| F7  | Runtime state stays in a git-ignored `.deck-canvas/` folder; exports in a git-ignored `build/` | rust: `tests/files.rs` git                                  | [x]    |
| F8  | A file the model does not understand is kept as it is and reported, never dropped              | rust: `model.rs` unknown fields; `tests/files.rs` not known | [x]    |

## 2. Live editing and merge

| ID  | Feature                                                                                  | Check                                                | Status |
| --- | ---------------------------------------------------------------------------------------- | ---------------------------------------------------- | ------ |
| L1  | Browser, MCP tools, Claude's Edit tool and git pulls merge into one live deck            | rust: `tests/files.rs` four writers                  | [x]    |
| L2  | Autosave half a second after the last change, atomic writes, own writes ignored          | rust: `tests/files.rs` saved                         | [x]    |
| L3  | Every tool write carries the version it was based on and is mapped forward               | rust: `versions.rs`; `tests/tools.rs` mapped forward | [x]    |
| L4  | Engine stops: the page keeps the deck, says so, and resyncs on return                    | e2e: `open.spec.ts` offline                          | [x]    |
| L5  | Claude's presence: the slide and element it works on are outlined, with one status line  | e2e: `presence.spec.ts`                              | [x]    |
| L6  | Every Claude change undoes in one step                                                   | e2e: `undo.spec.ts`                                  | [x]    |
| L7  | Slides land in the filmstrip as soon as each is laid out, while the rest is still coming | e2e: `stream.spec.ts`                                | [x]    |

## 3. Building with Claude (Claude's slides parity)

| ID  | Feature                                                                                             | Check                                                 | Status |
| --- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------- | ------ |
| C1  | `/deck-canvas:new`: titles, then every page, without waiting; "storyline first" stops at the titles | evals: `storyline-first`, `brief-to-deck`             | [x]    |
| C2  | Storyline: governing thought and one action title per slide, as sketch slides to reorder or cut     | e2e: `storyline.spec.ts`                              | [x]    |
| C3  | Inputs: Markdown, docx, xlsx, csv, pptx and images from the repo                                    | rust: `inputs.rs`; eval: `memo-and-sheet`             | [x]    |
| C4  | Missing facts become a visible placeholder that check flags and export warns about                  | rust: `check.rs` placeholder; `tests/tools.rs` export | [x]    |
| C5  | Chat edits name slides by number or title; only those change                                        | rust: `tools.rs` edit one slide                       | [x]    |
| C6  | Speaker notes: Claude writes them or the person types them; never on the slide                      | rust: `tests/tools.rs` notes; e2e: `notes.spec.ts`    | [x]    |
| C7  | Duplicate a deck (`duplicate_deck`)                                                                 | rust: `tests/tools.rs` duplicate                      | [x]    |
| C8  | Reads are outline-first: `read_deck` returns titles and element ids only                            | rust: `tools.rs` outline                              | [x]    |
| C9  | `look` renders a slide or one element to PNG for Claude, with no browser                            | rust: `tests/tools.rs` look                           | [x]    |

## 4. Canvas editor

| ID  | Feature                                                                              | Check                     | Status |
| --- | ------------------------------------------------------------------------------------ | ------------------------- | ------ |
| E1  | Select, multi-select, retype in place, drag, resize                                  | e2e: `select.spec.ts`     | [x]    |
| E2  | Drags snap to the layout grid; guides show alignment and spacing; arrow keys nudge   | e2e: `snap.spec.ts`       | [x]    |
| E3  | Add text, images (paste, drop or pick), tables, shapes, icons and connectors         | e2e: `insert.spec.ts`     | [x]    |
| E4  | Properties panel for font, colour and fill, limited to the pack's tokens             | e2e: `properties.spec.ts` | [x]    |
| E5  | Filmstrip: add, reorder, duplicate and skip slides; skipped slides are kept          | e2e: `filmstrip.spec.ts`  | [x]    |
| E6  | Storyline view (titles only, in order) one key away                                  | e2e: `storyline.spec.ts`  | [x]    |
| E7  | Undo and redo for the person's own edits                                             | e2e: `undo.spec.ts`       | [x]    |
| E8  | Command menu (Cmd/Ctrl-K) for every action; every action on a key                    | e2e: `command.spec.ts`    | [x]    |
| E9  | Copy and paste elements and slides, within and across decks                          | e2e: `clipboard.spec.ts`  | [x]    |
| E10 | Zoom and fit; the stage stays quiet and chrome fades while editing                   | e2e: `stage.spec.ts`      | [x]    |
| E11 | Light and dark chrome following the system; slides always draw in the pack's colours | e2e: `theme.spec.ts`      | [x]    |
| E12 | Group and ungroup; bring forward and send back; align and distribute                 | e2e: `arrange.spec.ts`    | [x]    |
| E13 | A toolbar over what is selected, and a right-click menu, for the most common changes | e2e: `bar.spec.ts`        | [x]    |

## 5. Charts, tables and diagrams

| ID  | Feature                                                                                               | Check                           | Status |
| --- | ----------------------------------------------------------------------------------------------------- | ------------------------------- | ------ |
| D1  | Charts from rows (inline or a CSV): column, bar, stacked, 100% stacked, line, area, combo             | rust: `chart.rs` types          | [x]    |
| D2  | More chart types: scatter, bubble, pie, doughnut, waterfall, funnel                                   | rust: `chart.rs` types          | [x]    |
| D3  | Cells are edited on the canvas, a chart's in a grid, a table's in place, and paste from a spreadsheet | e2e: `datagrid.spec.ts`         | [x]    |
| D4  | `set_data` changes data; the chart redraws on the canvas and in every export                          | rust: `tests/tools.rs` set_data | [x]    |
| D5  | Native tables: cell markup, column widths from content, a short table ends where its rows end         | rust: `table.rs`                | [x]    |
| D6  | `facts.json`: text cites a number; changing the fact updates every slide; check flags mismatches      | rust: `facts.rs`                | [x]    |
| D7  | Diagrams Claude draws as modules in the shape vocabulary; a validator runs before anything shows      | rust: `diagram.rs` validator    | [x]    |
| D8  | The person edits a diagram label in place; written back by id                                         | e2e: `diagram.spec.ts`          | [x]    |
| D9  | Comments attach to a named part of a diagram                                                          | e2e: `diagram.spec.ts` anchor   | [x]    |

## 6. Review: comments, suggestions and tweaks

| ID  | Feature                                                                                        | Check                                                    | Status |
| --- | ---------------------------------------------------------------------------------------------- | -------------------------------------------------------- | ------ |
| R1  | Comment on a slide, an element or a quoted range of text; threaded replies; resolve and reopen | e2e: `comments.spec.ts`                                  | [x]    |
| R2  | Ask AI on any selection, including several elements, reaches the session                       | rust: `tests/tools.rs` requests; e2e: `comments.spec.ts` | [x]    |
| R3  | Claude replies in the thread and resolves when asked                                           | rust: `tests/tools.rs` requests                          | [x]    |
| R4  | Claude's edits are direct while building new slides and suggestions once a slide has content   | rust: `tests/tools.rs` suggestions                       | [x]    |
| R5  | A slide with suggestions shows before and after with a one-line reason per change              | e2e: `suggest.spec.ts`                                   | [x]    |
| R6  | Accept or reject per change, per slide, or all                                                 | e2e: `suggest.spec.ts`                                   | [x]    |
| R7  | Tweaks: `add_tweak` binds a slider or toggle to model properties                               | rust: `tweaks.rs`; e2e: `tweaks.spec.ts`                 | [x]    |
| R8  | A deck-wide request arrives as one set of suggestions                                          | rust: `tests/tools.rs` in review                         | [x]    |
| R9  | Review state (Draft, In review, Approved)                                                      | rust: `tests/tools.rs` review state                      | [x]    |
| R10 | deck-reviewer agent reads the deck cold and never edits                                        | rust: `tests/skills.rs` can only read                    | [x]    |

## 7. Layout, fit and brand packs

| ID  | Feature                                                                                       | Check                          | Status |
| --- | --------------------------------------------------------------------------------------------- | ------------------------------ | ------ |
| P1  | Layouts are grids with named zones; content is placed by zone or by a box snapped to the grid | rust: `layout.rs`, `grid.rs`   | [x]    |
| P2  | Text is shaped and measured on the pack's real fonts (rustybuzz)                              | rust: `fonts.rs` metrics       | [x]    |
| P3  | The fit report names the frame and how many lines over; type never shrinks silently           | rust: `check.rs` fit           | [x]    |
| P4  | Density and bold share checked against the pack's targets                                     | rust: `check.rs` density       | [x]    |
| P5  | Rules: palette lock, banned finishes, font roles, title length, stock phrases                 | rust: `check.rs` rules         | [x]    |
| P6  | The same layout runs in the browser as WebAssembly while the person drags                     | e2e: `snap.spec.ts` drag       | [x]    |
| P7  | A neutral pack ships with open-licence fonts and the full layout catalog (about 25 layouts)   | rust: `pack.rs` neutral        | [x]    |
| P8  | The pack contract is a superset of a Claude design system folder, which loads as a pack       | rust: `packs.rs` design system | [x]    |
| P9  | The pack skill drafts a pack from brand files or a past `.pptx`                               | eval: `pack-from-deck`         | [x]    |
| P10 | Each deck records its kit and version; check notes a newer installed version                  | rust: `packs.rs` pin           | [x]    |

## 8. Present and export

| ID  | Feature                                                                                          | Check                                           | Status |
| --- | ------------------------------------------------------------------------------------------------ | ----------------------------------------------- | ------ |
| X1  | `.pptx` from the pack's template: text, native tables, charts with their workbook, shapes, notes | rust: `pptx.rs`; ci: `fidelity`                 | [x]    |
| X2  | Every chart opens to Edit Data in PowerPoint (embedded workbook)                                 | rust: `pptx.rs` workbook; ci: `fidelity`        | [x]    |
| X3  | Diagrams and icons export as native shapes, not pictures                                         | rust: `pptx.rs` shapes                          | [x]    |
| X4  | Two font options: the brand fonts, or standard fonts with every slide refitted                   | rust: `refit.rs`; `tests/exports.rs`            | [x]    |
| X5  | Every exported deck validates against the OOXML schema and opens headless without repair         | ci: `fidelity`, `scripts/ooxml`                 | [x]    |
| X6  | Vector PDF with fonts embedded, matching the canvas                                              | rust: `pdf.rs`; ci: `fidelity` own PDF          | [x]    |
| X7  | One self-contained HTML file with the slides, transitions and presenter view, no network         | rust: `html.rs`; e2e: `html.spec.ts`            | [x]    |
| X8  | The current slide as PNG                                                                         | rust: `tests/tools.rs` export png               | [x]    |
| X9  | Presenter view: current and next slide, notes, timer; audience window kept in step               | e2e: `present.spec.ts`                          | [x]    |
| X10 | Full-screen presenting from the canvas with keyboard control; transitions play                   | e2e: `present.spec.ts`                          | [x]    |
| X11 | Skipped slides drop out of presenting and export                                                 | rust: `tests/tools.rs`; e2e: `present.spec.ts`  | [x]    |
| X12 | Exports are scanned for tokens, local paths and secrets                                          | rust: `check.rs` leaks; `tests/tools.rs` export | [x]    |
| X13 | Claude or a person sets a slide's transition and the step each element appears on                | rust: `tests/tools.rs`; e2e: `present.spec.ts`  | [x]    |
| X14 | The notes export as a talk track to rehearse with: the line, the points, the time, what is next  | rust: `script.rs`; `tests/exports.rs`           | [x]    |
| X15 | A person exports from the canvas: every format, a download, and what to look at before sharing   | e2e: `export.spec.ts`                           | [x]    |

## 9. Embeds

| ID  | Feature                                                                                               | Check                                  | Status |
| --- | ----------------------------------------------------------------------------------------------------- | -------------------------------------- | ------ |
| M1  | An `embed` element holds a live block of another canvas (`EmbedRef`) and redraws when it changes      | rust: `embed.rs`; e2e: `embed.spec.ts` | [x]    |
| M2  | A missing canvas shows a quiet placeholder; the reference is kept                                     | rust: `embed.rs` placeholder           | [x]    |
| M3  | Embeds with rows export as native PowerPoint charts or tables; others as a picture plus the reference | rust: `tests/exports.rs`               | [x]    |
| M4  | The deck offers its own slides as embeds for other canvases (`view` = slide id)                       | rust: `embed.rs` offer                 | [x]    |

## 10. Claude Code plugin

| ID  | Feature                                                                                                                                      | Check                                                 | Status |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- | ------ |
| G1  | One process: the engine is the stdio MCP server and serves the canvas on 127.0.0.1                                                           | rust: engine tests; e2e: every spec                   | [x]    |
| G2  | Token in the link; Host and Origin checked; allowed hosts; lock file per repo; free-port fallback                                            | rust: engine `http` and `process` tests               | [x]    |
| G3  | MCP tools: open, read, storyline, build, converse, check and share groups (39 tools)                                                         | rust: `tests/tools.rs` every tool                     | [x]    |
| G4  | Skills: core, new, storyline, review, watch, export, pack, diagram                                                                           | ci: `claude plugin validate`; rust: `tests/skills.rs` | [x]    |
| G5  | Hooks: SessionStart checks the build; UserPromptSubmit announces requests; PostToolUse runs check; a comment to Claude wakes an idle session | rust: `tests/hooks.rs`                                | [x]    |
| G6  | Ships prebuilt: the engine binary in `scripts/`, never a top-level `bin/`; no LFS; no network                                                | ci: `release` job                                     | [x]    |
| G7  | Manifest declares no network hosts; `claude plugin validate --strict` passes                                                                 | ci: `engine` job                                      | [x]    |
| G8  | Eval suite of deck tasks, run on every new Claude model                                                                                      | ci: evals dry run in the `engine` job                 | [x]    |

## 11. Quality bar

| ID  | Feature                                                                               | Check                      | Status |
| --- | ------------------------------------------------------------------------------------- | -------------------------- | ------ |
| Q1  | WCAG 2.2 AA: axe finds no violations on the canvas, menus, dialogs and presenter view | e2e: `a11y.spec.ts`        | [x]    |
| Q2  | Screen-reader announcement when Claude edits a slide                                  | e2e: `a11y.spec.ts` live   | [x]    |
| Q3  | Reduced motion respected (transitions and Claude's presence)                          | e2e: `a11y.spec.ts` motion | [x]    |
| Q4  | A 30-slide deck opens in under a second once the engine runs                          | e2e: `perf.spec.ts`        | [x]    |
| Q5  | Nothing fetched at run time: fonts and icons bundled, CSP `self` only                 | e2e: `csp.spec.ts`         | [x]    |
| Q6  | Shared design system screenshots match canvas-design's fixtures                       | e2e: `design.spec.ts`      | [x]    |
| Q7  | The repo keeps to made-up names                                                       | ci: `names` job            | [x]    |
| Q8  | Lint, types, unit and end-to-end tests green in CI on every PR                        | ci: `ci.yml`               | [x]    |

## 12. Dense pages

| ID  | Feature                                                                                                                                                                        | Check                                       | Status |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------- | ------ |
| W1  | A slide is a file of plain HTML; what is written reads back the same, and slides saved as JSON open and are converted                                                          | rust: `web/file.rs`; `store.rs` older decks | [x]    |
| W2  | Rows, columns, grids and tables with formatted cells draw alike in the canvas and as native parts of PowerPoint                                                                | e2e: `pages.spec.ts`; rust: `pptx_flow.rs`  | [x]    |
| W3  | A box of a row or grid can be dragged to any place, nothing else moves, and it can go back                                                                                     | e2e: `pages.spec.ts`                        | [x]    |
| W4  | What a slide cannot hold is refused when Claude writes it, with what to use instead; in a file it is kept and named                                                            | rust: `tests/tools.rs`; `web/file.rs`       | [x]    |
| W5  | A harmful or broken slide file neither runs, hangs nor crashes anything                                                                                                        | rust: `tests/hostile.rs`                    | [x]    |
| W6  | Claude's answers after a change have the picture, the places and the problems; it can arrange, restyle and take back its change; a rewrite keeps ids and loses nothing unnamed | rust: `tests/tools.rs`                      | [x]    |
| W7  | Recipes for a status page, a journey map and a swimlane, each with a finished page that keeps its limits                                                                       | rust: `tests/skills.rs`                     | [x]    |
| W8  | On 120 slides: the first shows within 3 s, then 1 s; another slide and a selection within 100 ms; a drag and a letter within 50 ms; no thumbnail blank for over 100 ms         | e2e: `speed.spec.ts`                        | [x]    |

## Out of reach on one machine

Live co-editing between people, with who is on each slide shown on the thumbnails, needs a hosted sync
service and is not built here. Team review goes through git and the offline HTML copy. Google Slides
and Canva exports are not offered; the `.pptx` imports into both.

# deck-canvas

Build slide decks with AI in a live canvas. deck-canvas is a plugin for Claude Code. You and the AI
work on the same slides at the same time: you in the browser, the AI through its tools. The deck is a
folder of small text files in your project, and it exports as a PowerPoint file in which text, tables,
charts and diagrams can still be edited.

It is for anyone who makes decks that have to argue something, such as a steering group readout, a
business case or a project review, and who wants help with the pages without giving up control of them.

![The canvas: slides on the left, the open slide with a chart in the middle, and its settings on the right](assets/readme/canvas.png)

## Install

The first version is not released yet. Until it is, these commands do not work.

```sh
claude plugin marketplace add ryantsullivan/canvas-suite
claude plugin install deck-canvas@canvas-suite
```

It needs Claude Code on 64-bit x86 Linux or Windows, and a browser. There is nothing else to install, and the
plugin fetches nothing from the network when it runs.

To update later, run these and restart Claude Code:

```sh
claude plugin marketplace update canvas-suite
claude plugin update deck-canvas@canvas-suite
```

Where GitHub cannot be reached, download the
[`release` branch](https://github.com/ryantsullivan/deck-canvas/tree/release) elsewhere and copy that folder
over. Give its path to `claude plugin marketplace add`, then install `deck-canvas@deck-canvas`.

## Your first deck

1. Start Claude Code in your project and say what you need, or use the command:

   ```
   /deck-canvas:new A six-slide readout for the steering group on the claims trial. The numbers are in trial.xlsx.
   ```

2. The AI makes the deck and gives you a link that starts with `http://127.0.0.1`. Open it in your browser.
3. The AI writes the storyline, which is one title for each slide, and then builds the pages. You can
   reorder, reword or cut the titles meanwhile. To agree on them first, say "show me the storyline first".
4. Watch the slides arrive, and edit any of them while the AI works on the rest.
5. Choose Export at the top of the canvas, or ask the AI for the PowerPoint file.

The AI can read Word, Excel, PowerPoint, CSV, Markdown and picture files from your project. When it does
not have a number, it leaves a marked placeholder on the slide.

To begin from the canvas instead, choose All files at the top left. That page shows every file in your
project that a canvas opens, the last changed first, and a title there makes a new deck. Search looks at
titles and at the words on every slide, and opens the deck at the slide it found. Right-click a deck to
rename, duplicate or delete it. Deleted files are listed there too, so you can bring one back later.

![All files: a picture of each deck with its title, the number of slides and when it changed](assets/readme/all-files.png)

## What it does

### Work with the AI on the same slides

Type on a slide, drag and resize things, and add text, tables, shapes, icons, pictures and connectors.
Everything snaps to the layout's grid. Select a large empty box to put a table, a chart or a picture in
it. Shift-click on the slide to pick several things and move or resize them together, or in the list on
the left to pick several slides, then move, copy or delete them. An outline shows which slide and which
part the AI is working on.

New slides are written straight into the deck. Once a slide has content, the AI's changes arrive as
suggestions: you see the slide before and after with a reason for each change, and accept or reject them
one by one or all together. Your own undo and "Undo the AI's last change" are separate.

The AI menu at the top says whether the AI is listening, and there you choose whether its changes
always wait for you or go straight in. Review, beside it, goes to the suggestions and comments that are
open, and its menu marks the deck as a draft, in review or approved.

![A slide shown before and after a suggested title, with the AI's reason and buttons to accept or reject](assets/readme/suggestion.png)

### Dense pages

For a page that people read, such as a program status, a journey map or a process with who does what,
the AI arranges rows, columns, tables and cards by itself. Drag any part of it to any place: the rest
stays where it is, and "Put back" returns it. In PowerPoint it is all text, tables and shapes that you can
edit.

![A one-page program status: a state, a table of workstreams, milestones, risks and decisions](assets/readme/dense-page.png)

### Ask AI about anything

Select something and choose Ask AI, or write @ai in a comment. The AI hears of it at once, also
when Claude Code is waiting for you, answers in the thread and suggests the change. Reply there to go
on. Small marks on the slide and in the list on the left show where the open comments are.

Other comments are for people, until you ask the AI to work through them with `/deck-canvas:review`.

![A diagram is selected, and a question for the AI about it is typed in the side panel](assets/readme/ask-claude.png)

### Start with the story

The storyline view shows the one thought the deck argues and the title of every slide, in order. Read the
titles alone to see whether the argument holds, and change it there before any page is built.

![The storyline view, with the governing thought above a list of eight slide titles](assets/readme/storyline.png)

### Charts and tables with real data

There are 15 kinds of chart, among them column, bar, line, area, combo, waterfall, funnel, scatter and
bubble, each picked from a small picture of itself. A line of another size than the columns under it gets
a scale of its own. Double-click a chart to edit its numbers, or paste them from a spreadsheet. A table is
typed right in its cells: Tab goes to the next one, and past the last it adds a row. You can sort the
bars, pick one out, and add a target line or a growth arrow that is worked out from the data. A number
that appears on several slides can be kept in one place, so that changing it changes every slide.

![A chart is selected, with its data in a grid under the slide and its options on the right](assets/readme/chart-data.png)

### Diagrams you can edit

The AI draws flows, swimlanes, roadmaps, org charts and other diagrams from plain shapes. Change a label
by typing over it, or comment on one part of the diagram. In PowerPoint, every box and arrow is a shape.

### Present

Present full screen, or with a second window that has the next slide, your notes and a timer. Slides can
have transitions, and parts of a slide can appear step by step.

![Presenter view: a timer, the slide on show, the next slide, and the speaker notes](assets/readme/presenter.png)

### Export

| Format     | What you get                                                                    |
| ---------- | ------------------------------------------------------------------------------- |
| PowerPoint | Text, tables, charts with their data, diagrams and notes, all still editable    |
| PowerPoint | The same in standard fonts, for people who do not have the deck's fonts         |
| PDF        | Every slide as it looks in the canvas                                           |
| Web page   | One file that opens offline in any browser, with transitions and presenter view |
| Picture    | The open slide as a PNG                                                         |
| Talk track | The speaker notes as a script to rehearse with                                  |

Files go to the `build` folder of your project, which git ignores. Before you share a deck, a card lists
what to look at first, such as a placeholder that is still open. An export stops if the deck holds a key,
an access token or a path on your computer.

PowerPoint, PDF and web page files name you as the author, with the name that git uses for your commits.
To use another name, set `DECK_CANVAS_AUTHOR` before you start Claude Code. If git has no name for you, or
you set that to nothing, the files name no author.

![The export menu, open over a slide with two charts](assets/readme/export.png)

### Your own brand

A brand pack holds the colors, fonts, layouts and rules a deck follows. A neutral one is included.
Give the AI a template or a past deck and run `/deck-canvas:pack` to make your own. The AI's check
then looks for text that does not fit, crowded slides and anything the pack does not allow.

### Light and dark

The canvas follows your system's light or dark setting, or the one you pick under Theme in the View menu.
Every canvas on the same address then uses it. The slides keep their own colors.

![The canvas in the dark theme, with a slide of headline numbers over a line chart](assets/readme/dark.png)

## Commands

You can ask for any of these in your own words too.

| Command                  | What it does                                               |
| ------------------------ | ---------------------------------------------------------- |
| `/deck-canvas:new`       | Starts a deck from a brief, notes or files                 |
| `/deck-canvas:storyline` | Works out the story before the slides                      |
| `/deck-canvas:diagram`   | Draws a diagram on a slide                                 |
| `/deck-canvas:review`    | Works through the comments on a deck                       |
| `/deck-canvas:watch`     | Keeps listening for your requests where hooks are off      |
| `/deck-canvas:pack`      | Makes a brand pack from a template, a past deck or a guide |
| `/deck-canvas:export`    | Checks the deck and exports it                             |

For a second opinion, ask the AI to have the deck-reviewer read the deck. It checks the story, the
numbers and every page, and never edits.

### Keys

In the canvas, the command menu (in the View menu too) lists every action with its keys, and finds a kind of chart, a setting or
a transition when you type its name. It finds the files of your project as well, by title or by what they say. These are the ones to know first; on a
Mac keyboard, use Cmd for Ctrl and Option for Alt.

| Keys        | Action                      |
| ----------- | --------------------------- |
| Ctrl+K      | Command menu                |
| Alt+S       | Storyline                   |
| Alt+N       | New slide                   |
| Alt+A       | Ask AI                      |
| Alt+M       | Comment                     |
| Ctrl+Z      | Undo your last change       |
| Alt+Z       | Undo the AI's last change   |
| Ctrl+Alt+.  | Next suggestion             |
| Ctrl+Enter  | Present from this slide     |
| Alt+Shift+S | Present with presenter view |

## Where a deck is kept

A deck is a folder in your project, such as `decks/claims-trial.deck/`:

| File            | What it holds                                     |
| --------------- | ------------------------------------------------- |
| `deck.json`     | The title, the brand pack and the order of slides |
| `slides/`       | One HTML file for each slide                      |
| `notes/`        | Speaker notes, one Markdown file for each slide   |
| `diagrams/`     | The drawing behind each diagram                   |
| `comments.json` | Comments and the AI's replies                     |

Changes are saved as you make them. Commit the folder to keep a history, and share it as you share
code. An edit to one slide changes only that slide's file.

## Good to know

- **It runs on 64-bit x86 Linux and Windows 10 or later.** There is no version for macOS or ARM. The
  Windows program is not signed, so a computer that your organization manages may block it.
- **It is for one person and the AI.** Several people cannot edit the same deck live. Share the folder
  through git, or send the web page for others to read.
- **Exports go one way.** Changes made in PowerPoint do not come back to the deck, so make them in the
  canvas and export again.
- **Exports are tested against the PowerPoint file format and in LibreOffice**, not yet in every version
  of PowerPoint. Look through a file before you send it.
- **There is no direct export to Google Slides.**
- **The canvas is served on your own machine.** The link holds an access token, so treat it like a
  password, above all on a computer you share.

## When something is wrong

**The link does not open.** The canvas runs while Claude Code is open in the project. Start it again and
ask for the link. If Claude Code runs on another machine, such as a cloud dev environment, forward
the port in the link (4418 unless it is taken) to the same port on your computer.

**The forwarded page is refused.** By default the canvas answers only to addresses on its own machine. Set
`CANVAS_ALLOWED_HOSTS` to the host name your environment gives the page, such as
`4418-preview.dev.example` or `*.dev.example`, before you start Claude Code.

**Port 4418 is in use.** The canvas takes the next free port, and the link shows which. To choose one, set
`DECK_CANVAS_PORT` before you start Claude Code.

**The canvas says it is offline.** Claude Code has stopped or lost the canvas. Leave the page open and
start Claude Code in the same project: the page connects again.

**The AI does not answer a comment.** Only Ask AI, or @ai in the comment, sends it to the AI. If
you did that, hooks may be turned off in Claude Code: run `/deck-canvas:watch`, or write anything
there.

**Claude Code says that a deck-canvas hook or its engine failed to start.** The machine is not 64-bit x86
Linux or Windows, a file is missing, or security software blocked `scripts/deck-canvas-engine.exe`. For a
missing file, uninstall the plugin and install it again. For a blocked one, ask whoever manages the
computer to allow it.

**The fonts look different in PowerPoint.** The deck's fonts are not installed on that computer. Export as
PowerPoint in standard fonts instead.

<!-- source-only -->

## Develop

```sh
cargo test                      # the model, the live deck, the store and the tools
cargo build --release --target x86_64-unknown-linux-musl -p deck-canvas
cargo build --release --target x86_64-pc-windows-gnu -p deck-canvas   # needs gcc-mingw-w64-x86-64
pnpm install && pnpm canvas     # the page, in canvas/dist
node scripts/assemble-plugin.mjs --out out/plugin --web canvas/dist \
  --engine target/x86_64-unknown-linux-musl/release/deck-canvas-engine \
  --engine-windows target/x86_64-pc-windows-gnu/release/deck-canvas-engine.exe
claude plugin validate --strict out/plugin
```

`docs/PARITY.md` is the definition of done,
`docs/ARCHITECTURE.md` explains how the parts fit, and `docs/DECISIONS.md` logs the defaults chosen along
the way.

`evals/README.md` explains the eval suite. The `Release` workflow builds the plugin, installs it from a
marketplace, checks the installed copy and searches it for what must not be published. Run on main with
"publish" ticked, it also publishes to the `release` branch, which is where the shared marketplace
([canvas-suite](https://github.com/ryantsullivan/canvas-suite)) installs from.

The pictures above come from `examples/readme.deck`. `pnpm readme:pictures` takes them again after
`pnpm canvas` and `cargo build -p deck-canvas`; look at each one before you commit it. The parts of this
file between `source-only` marks are left out of the plugin people install.

<!-- /source-only -->

## License

[MIT](LICENSE). The fonts, icons and open-source libraries it includes keep their own licenses, listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<!-- source-only -->

After a change to `Cargo.lock` or `pnpm-lock.yaml`, run `node scripts/notices.mjs` to bring the notices
up to date.

<!-- /source-only -->

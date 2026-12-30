# UX review

Standard: canvas-design at 49caa02. Build: 8a88d48, on main, with the fixes below. Round 12, 2026-12-28. Result: passes once the fixes are looked at on main.

The latest review only. `docs/UX-REVIEW.md` in canvas-design says how a review is done and what passes. All four rounds were done by a new reviewer, on a build installed from the README.

## Tasks

| Task                                                       | Finished without help | Against the best apps                 | Notes                                                                |
| ---------------------------------------------------------- | --------------------- | ------------------------------------- | -------------------------------------------------------------------- |
| Install, and get a first deck by asking                    | Yes                   | Better                                | A finished, checked deck from one request                            |
| Make a second deck from the page of all files              | Yes                   | As good                               |                                                                      |
| Build a real deck of six slides                            | Yes                   | Better for charts, as good for tables | Table cells were typed in a panel in the first look (153)            |
| Change how it looks                                        | Yes                   | As good                               | Several things could not be resized together in the first look (154) |
| Work by keyboard and right-click                           | Yes                   | As good                               |                                                                      |
| Ask Claude, then accept and reject                         | Yes                   | Better                                | Before and after on the slide itself                                 |
| Comment, reply, resolve and find                           | Yes                   | As good                               |                                                                      |
| Make mistakes, and stop the engine in the middle of a word | Yes                   | Better                                | The words come back                                                  |
| Export, and open the file                                  | Yes                   | As good                               | Opened in LibreOffice, not in PowerPoint                             |
| Dark, 720 px wide, and 200% zoom                           | Yes                   | As good                               |                                                                      |

Claude's side was played through its tools. The comparison is from knowledge of the best-known slide editors, not from using them side by side.

## Rules

Every rule was marked. All hold with the fixes, but for:

| Rule | Mark                 | Why                                                                    |
| ---- | -------------------- | ---------------------------------------------------------------------- |
| H10  | Not measured here    | The page is shared, and was measured with 5,000 files in canvas-design |
| W4   | Holds as far as seen | Tried with emulated touch, not on a touch laptop                       |

## Findings

Those of round 12. Rounds 1 to 11 had 138 more, 14 to 151, and all are fixed.

| Id  | Rank  | What a person sees                                             | Rule           | Fixed in |
| --- | ----- | -------------------------------------------------------------- | -------------- | -------- |
| 152 | Major | "Saved" is said while typed words are only in the page         | T7, E4         | Round 12 |
| 153 | Major | A table's words are typed in a panel, not in the table         | S6, comparison | Round 12 |
| 154 | Major | Several things cannot be resized together                      | S1, K3         | Round 12 |
| 155 | Major | "All files" breaks over two lines with a long title at 720 px  | W1, L2, E6     | Round 12 |
| 156 | Minor | The address without a deck opens an older list of decks        | H1, X3         | Round 12 |
| 157 | Minor | The toolbar covers half of a comment's mark                    | S3, C7         | Round 12 |
| 158 | Minor | Escape does not leave Compare                                  | S7             | Round 12 |
| 159 | Minor | A right-click on a comment's mark opens the slide's menu       | R2             | Round 12 |
| 160 | Minor | The Transition field is taller and lighter than those above it | L2             | Round 12 |
| 161 | Minor | The second and third shape put in are a little out of line     | L2             | Round 12 |
| 162 | Minor | With the canvas stopped, Align stays lit in a dimmed panel     | L3             | Round 12 |
| 163 | Minor | The picture of a slide to place shows empty boxes and hints    | L4             | Round 12 |
| 164 | Minor | A note touches the field of the tweak above it                 | L2             | Round 12 |
| 165 | Minor | Words typed right after Alt+M can land in the title            | K1             | Round 12 |

## Can wait

| What                                                                                        | Why                                                             |
| ------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| The one line that keeps "All files" together is in this repo's own styles                   | It moves to canvas-design with the next change there            |
| Which of two areas PowerPoint paints in front (147)                                         | The file has to be opened in PowerPoint once                    |
| Not tried: PowerPoint itself, a touch screen, a screen reader, a session with a real Claude | Each needs a device or a program that the reviewer did not have |

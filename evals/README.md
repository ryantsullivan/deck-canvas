# Evals

Deck tasks a person would ask for, run against a real model with the real engine, and graded. Run them
when a new Claude model comes out, and after a change to the skills, the tools or their descriptions.

## Run them

`claude plugin eval` needs an assembled plugin and a signed-in Claude Code, and every run is a real
model call. From the repo root:

```sh
pnpm install && pnpm canvas
cargo build --release --target x86_64-unknown-linux-musl -p deck-canvas
node scripts/evals.mjs --model <model>                  # every case, three runs each
node scripts/evals.mjs --model <model> --tag parity     # the cases of the parity gate
node scripts/evals.mjs --model <model> --case swimlane --runs 1
```

`scripts/evals.mjs` assembles the plugin, starts the real engine in each run and grants its tools. It
passes on any other option of `claude plugin eval`. The `Evals` workflow does the same from the Actions
page, with the model as its input and the `ANTHROPIC_API_KEY` secret.

## Without a model

`node scripts/evals-check.mjs` runs in CI before a pull request merges. For each case it prepares the
workspace, opens its decks, and checks two things that make a score worth reading:

- **No grader passes before Claude has done anything**, unless it guards something Claude must leave
  alone. A guard's name starts with keeps, leaves, does-not, changes-no, edits-no, builds-no, draws-no,
  accepts-no, invents-no or loads-no.
- **Every grader on tool calls or files passes on the case's `solution.json`**, a list of tool calls that
  solves the task on the real engine. In it, `=Read` is one of Claude's own tools, of
  which only `=Write` does anything, and `$cover` is the
  cover slide `new_deck` made.

## Write a case

A case is a folder with `prompt.md` (what the person types), `graders/` and, if it needs files, a
`case.yaml` that names `fixture.sh`. `fixtures/claims.deck` is a small deck to start from. Grade what the
person gets, and prefer a check on a file or a call to a judge's opinion. Companies and figures are made
up.

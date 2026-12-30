---
name: new
description: >-
  Start a new slide deck in the live canvas from a brief, notes or files. Use when the person asks to
  make, build or draft a deck, slides or a presentation, or types /deck-canvas:new.
argument-hint: '[brief, or a template deck and a title]'
---

# Start a deck

Load the `deck-canvas` skill first if it is not loaded; it has the rules this one relies on.

What the person asked for: $ARGUMENTS

## 1. Know enough to start

Start with the files they named and the notes in their message. Word, Excel and PowerPoint files open
with `read_input`. For a spreadsheet or a long document, take the facts you need and note where each
came from. You need the audience, what they should decide or do, and the facts. Infer what you can and
say what you assumed. Ask one short question only when the answer changes the whole deck. When a fact is
missing, put a placeholder on the slide and carry on.

## 2. Create it

- `new_deck {path, title}` with a path such as `decks/q1-review.deck`. If the repo already keeps its
  decks somewhere (`list_decks`), use that folder.
- When they name a brand, or `read_pack` with no arguments lists a pack of their own, pass it as `pack`.
  When they hand over a template or an old deck to match, make the pack first with `/deck-canvas:pack`.
- When they name a deck to start from, such as the team's steering pack, copy it with
  `duplicate_deck {path, to, title}` instead, `open_deck` the copy for its link, and keep its structure.
- Give the person the canvas link at once, so they can watch the deck take shape.

## 3. Storyline, then pages

Write the storyline with `/deck-canvas:storyline`: the thought, and one action title per slide, with
no pages built.

- **By default, build on without asking.** Say in a line that the storyline is in the canvas, where they can
  reorder, retitle or cut while you build.
- **If they asked for the storyline or an outline first**, stop there. List the titles and ask for a
  go-ahead.

## 4. Build

The person may change the order or the titles at any time, and theirs stand. Read the deck again before the
first page and after every few, and build what it says now. If they ask you to stop, stop.
Slide by slide, in order: `build_slide {path, slide, based_on, html, notes}`, look at the picture it
answers with, fix, next.
`based_on` is the sketch's `version` from that last read. Always give it: when the person has changed the
title since, the call is refused instead of writing over theirs. Then read again and build on their title.
`slide` is the sketch's id, so the page takes its place; without it you add a second slide. The call
replaces the whole sketch, so include the title. Fix your own new slides with `mode: "direct"`.
Pick the layout that fits the evidence, and vary it: a deck of bullet slides is a document.

Write speaker notes as the line to say, then two to four points. If the deck is to be read rather than
presented, each slide has to stand on its own, and notes are optional.

## 5. Finish

`check` the whole deck and fix its errors. Then tell the person, in a few lines: what the deck argues,
which placeholders need a fact from them, and what you assumed. Suggest a cold read by the
deck-reviewer agent before it goes to anyone else.

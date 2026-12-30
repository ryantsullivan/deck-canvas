---
name: storyline
description: >-
  Shape a deck's argument before its pages: the governing thought and one action title per slide, as
  sketch slides in the canvas. Use for a storyline, ghost deck, outline or narrative, when a deck's
  story does not hold together, or on /deck-canvas:storyline.
argument-hint: '[deck, and what it has to argue]'
---

# Storyline

Load the `deck-canvas` skill first if it is not loaded.

The request: $ARGUMENTS

## Find the argument

1. **The audience and the ask.** Who reads it, and what should they decide or do afterwards?
2. **The governing thought**: the one sentence the deck argues, specific enough to disagree with.
   "Put intake automation in both queues in Q3, for 1,900 hours a quarter" is one. "An update on
   intake automation" is a topic.
3. **The line of reasoning.** Situation (what everyone agrees on), complication (what changed or does
   not work), resolution (what to do and why it works), ask (the decision, with owner and date). Give
   the first two only as many slides as this audience needs.

## Write the titles

- One slide, one point, one title: a full sentence with its number or its "because", in two lines at
  most.
- Read the titles alone, in order. They should make the argument with no slide open. If two titles
  make the same point, merge them. If one needs "and", split it or choose.
- Put the answer early: the executive summary comes right after the cover.
- Only claim what the facts support. Where the deck needs a number nobody has given, write the title
  without it, tell the person which number would make the point, and give the slide a `data-waiting` part
  for it when you build the page. Never leave a gap such as "[x]" in a title; check cannot see it.
- Length follows the argument. Most decisions need five to twelve slides.

## Put it in the canvas

`set_storyline {path, thought, slides}` writes it all as sketch slides. On a deck that has slides,
`read_deck` first and pass every slide: the ones you keep by `id`, new ones without, and any to drop in
`remove`. Never drop a slide that has content without the person's word; skip it with `skip_slide`.

A deck in review does not take a new storyline. Propose changes with `reorder_slides` and
`edit_slide`, which land as suggestions.

If the person asked for a whole deck, go on to its pages with `/deck-canvas:new`. If they asked only for the
storyline, or to see it first, list the thought and the titles, name the weakest link in the argument, and
ask for a go-ahead before building pages.

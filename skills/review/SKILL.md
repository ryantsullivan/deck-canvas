---
name: review
description: >-
  Work through the comments on a deck: turn reviewers' points into suggestions, answer each thread and
  list what still needs an owner. Use when the person asks to address, apply or fold in feedback or
  comments on slides, or types /deck-canvas:review.
argument-hint: '[deck]'
---

# Work through a review

Load the `deck-canvas` skill first if it is not loaded.

Which deck: $ARGUMENTS

1. **Read it all first.** `read_deck`, then `get_feedback {path}` for the threads that wait on you. When
   the person means every comment, read the other open threads in the deck's `comments.json` too.
   Comments that pull in opposite directions, or share a cause, are easier to see together.
2. **Settle conflicts before you edit.** Where two reviewers disagree, or a comment changes what the
   deck argues, ask the person, and carry on with the rest.
3. **Make each change as a suggestion.** Pass `mode: "suggest"`, a `reason` that names the point it
   answers, and one `batch` for the whole pass, so the person can take it all at once or piece by piece.
   Change only what the comment asks. If a new number appears elsewhere in the deck, change it there
   too, in the same batch. Diagrams, notes and skipping a slide have no suggestion form: say what you
   would change in the thread, and make the change once the person agrees.
4. **Answer every thread** with `reply`: what you suggested, or why not. "The source says 1,400, so I
   kept it" is a good answer. Do not `resolve`; the reviewer closes their own thread.
5. **Never fill a gap with a guess.** A comment that needs a fact you do not have becomes an open item.
6. **`look`** at each slide you touched and **`check`** it, with `suggested: true`.

End with a short list for the person: what you suggested, by slide; what you left and why; and what
needs an owner, with a suggested name only if the comments give one.

For a cold read of the deck itself, rather than an answer to comments, use the deck-reviewer agent.

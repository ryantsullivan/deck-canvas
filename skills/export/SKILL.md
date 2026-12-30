---
name: export
description: >-
  Check a deck and export it to PowerPoint, PDF, a single HTML file, a PNG of one slide or a talk
  track. Use when the person asks to export, download, send, share or print a deck, wants the .pptx or
  a script to rehearse with, or types /deck-canvas:export.
argument-hint: '[deck] [pptx | pdf | html | png | script]'
---

# Export a deck

Load the `deck-canvas` skill first if it is not loaded.

The request: $ARGUMENTS

1. **Pick the format.** `pptx` when others will edit it, and the default when they do not say; `pdf` to
   read or print, exactly as in the canvas; `html` for one file that presents offline with notes and a
   timer; `png` for one slide; `script` for the speaker notes as a talk track to rehearse with.
2. **`check {path}` first.** Placeholders need a fact from the person: name them. For an error you can
   fix without changing what the deck says, such as a line too many, suggest the fix. The export holds
   only what is accepted, so when suggestions are open, yours or older ones, say so and let the person
   take them first, or export as it is if they said not to wait.
3. **`export {path, format}`.** For a `.pptx` going to people without the pack's fonts, pass
   `fonts: "standard"`: every slide is fitted again in fonts they have, and a note names any text that
   is still too long, which needs fewer words. Skipped slides are left out.
4. If the export is refused because the deck holds a link token, a local path or a key, say where it
   is. Take it out only if it is plainly a leftover; otherwise ask.
5. **Say where the file is** (`build/…`, which git ignores), and what the warnings mean for whoever
   opens it. Do not call it ready while a placeholder or an error is open.

In PowerPoint, text, tables, charts with their data, and diagrams stay editable. Changes made there do
not come back to the deck folder, which stays the source, so make changes here and export again.

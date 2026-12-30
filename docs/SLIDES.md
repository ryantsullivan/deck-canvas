# The slide format

A slide is one file, `slides/<id>.html`: a `<section>` of plain HTML on a page of 1280 by 720 pixels.
This is the list of what one can hold. How to write a good one is in
[the skill's guide](../skills/deck-canvas/references/slides.md), which this does not repeat.

The deck reads a small, fixed part of HTML and CSS. A browser shows most of a slide file as it is, but
what draws it everywhere is our own layout (`crates/deck-model/src/web`), so the canvas, the check, the
pictures and PowerPoint agree.

## Rules of the file

- **One thing, one line.** An element that holds only words is one line; one that holds others has each
  on its own. A change to one element is a change to one line in git.
- **Every element has an id** once the deck has written the file, and keeps it. Comments point at it.
- **A file nobody changes stays the same to the last byte**, however it was written. The first change to a
  slide that was written by hand puts it in the deck's own form.
- **What the deck does not know is kept and named.** An unknown tag or attribute in a file stays in it,
  the check names it, and it is not drawn. A tool that writes a slide refuses it and says what to use.
- **A file is at most 1 MB**, 40 elements deep. Pictures, data and drawings are files of their own.
  When a slide grows past that, the rest of the deck is still saved, and the slide is kept in `too-large/`.
- `deck.json` has `"version": 2`. Slides saved as JSON by an older version still open. They are written as
  HTML at once, and the old files are set aside in `before-html/`.

## Tags

| Tags                                                                    | What they are                                                   |
| ----------------------------------------------------------------------- | --------------------------------------------------------------- |
| `section`                                                               | The slide                                                       |
| `style`                                                                 | Its class rules, once, first                                    |
| `div`, `header`, `footer`, `aside`                                      | A box, which can hold others                                    |
| `h1`, `h2`, `h3`, `p`, `ul`, `li`                                       | Words. `h1` is the title                                        |
| `span`, `b`, `strong`, `i`, `em`, `a`, `br`                             | Within words. A link goes to `https:`, `http:` or `mailto:`     |
| `table`, `colgroup`, `col`, `thead`, `tbody`, `tfoot`, `tr`, `th`, `td` | A table, a native one in PowerPoint                             |
| `img`                                                                   | A picture of the deck folder                                    |
| `chart`                                                                 | A native chart: its rows are CSV inside it, or a file in `data` |
| `diagram`                                                               | A drawing module of `diagrams/`                                 |
| `connector`                                                             | A line that follows the two elements it joins                   |
| `block`                                                                 | A live block of another canvas                                  |
| `other`                                                                 | Something a newer version wrote, kept as it is                  |

## Attributes

| Attribute                                                                        | On              | What it says                                                                                  |
| -------------------------------------------------------------------------------- | --------------- | --------------------------------------------------------------------------------------------- |
| `data-layout`, `data-transition`                                                 | `section`       | A layout of the pack; how the slide comes in                                                  |
| `id`, `class`, `style`                                                           | anything        | As in HTML                                                                                    |
| `data-zone`                                                                      | an element      | Its zone of the layout                                                                        |
| `data-box="x y w h"`                                                             | an element      | Its own place on a slide with a layout, in pixels                                             |
| `data-moved="x y w h"`                                                           | an element      | Where someone put a part of a row or grid. Its room stays, or closes with `closed` at the end |
| `data-shape`, `data-icon`                                                        | a box or `span` | A shape instead of a rectangle; an icon                                                       |
| `data-step`, `data-name`, `data-group`                                           | an element      | The click it appears on; its name; a group                                                    |
| `data-waiting`                                                                   | words           | They say what is still missing                                                                |
| `data-anchor`, `data-line`, `data-weight`, `data-dash`, `data-route`, `data-fit` | an element      | Looks that CSS has no word for                                                                |
| `from`, `to`, `from-side`, `to-side`, `arrow`, `label`                           | `connector`     | What it joins, and how                                                                        |

## CSS

- **Layout:** `display` (block, inline, inline-block, flex, grid, none), `position` (relative, absolute)
  with `top`, `right`, `bottom`, `left` and `inset`; `width` and `height` with their `min-` and `max-`;
  `margin`, `padding`, `gap`, `aspect-ratio`; `flex`, `align-*`, `justify-*`; `grid-template-*`,
  `grid-auto-*`, `grid-column`, `grid-row`; `table-layout`, `vertical-align`.
- **Looks:** `background`, `color`, `border` and each side of it, `border-radius`, `stroke-width`,
  `stroke-dasharray`.
- **Words:** `font-size`, `font-weight`, `font-style`, `font-family`, `line-height`, `letter-spacing`,
  `text-align`, `text-transform`, `white-space`, `writing-mode`.
- **Selectors** are tags, classes and ids, one inside another with a space or `>`, and `:first-child`,
  `:last-child`, `:nth-child()`.
- **Values** come from the pack as `var(--accent)` or `var(--body)`; exact ones work too. The house style
  (`crates/deck-model/src/web/house.css`) comes before the slide's own rules.

Nothing else is read: no `@` rules, shadows, opacity, transforms, `z-index`, `order` or `float`, no
scripts, and nothing from the web.

## Where our layout differs from a browser

A row that wraps inside a grid column of automatic width is laid out narrower than in a browser. Give the
column a width, or a share such as `1fr`.

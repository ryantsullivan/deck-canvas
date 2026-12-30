# How a slide is written

A slide is one `<section>` of HTML, 1280 by 720 pixels. A part of it stands where the pack's layout has
a zone for it, or where rows, columns and grids put it. Either way it stays editable, and goes to
PowerPoint as real text, tables, charts and shapes.

- **A pack's layout** for a slide of one or two parts: `data-layout` on the section, `data-zone` on each
  part. The type, sizes and places come with it.
- **Rows and grids** for a dense page, or one no layout fits. Leave `data-layout` out.
- **For a program status, a journey map or a swimlane, read the recipe first:** `pages/status.md`,
  `pages/journey.md` or `pages/swimlane.md` beside this folder. Each has limits that keep the page
  readable, and a finished page beside it to start from.

## With a layout

<!-- prettier-ignore -->
```html
<section data-layout="exhibit-rail">
  <h1 id="title" data-zone="title">Automating intake frees <b>1,900 hours</b> a quarter by Q4</h1>
  <chart id="hours" data-zone="main" type="column" exhibit="Hours freed per quarter, 2027"
    source="Larkspur Mutual time study, 2026 (illustrative)" labels highlight="Q4">
Quarter,Hours
Q1,300
Q2,800
Q3,1300
Q4,1900
</chart>
  <p id="why" data-zone="rail"><b>Most of the gain</b> comes once both queues share one checklist</p>
</section>
```

`read_pack` lists the layouts of the deck's own pack, with their zones. These are the neutral pack's
for the slides that come up most:

| The slide says                           | Layout                                            |
| ---------------------------------------- | ------------------------------------------------- |
| One number or trend, and what it means   | `exhibit-rail`, `exhibit-band`, `big-number`      |
| One chart or table that needs the width  | `exhibit`, `table`                                |
| Two things measured side by side         | `two-exhibits`, `stacked-exhibits`                |
| How we are doing on several measures     | `scorecard`, `four-exhibits`                      |
| Before and after, or this option or that | `comparison`, `two-columns`                       |
| Three or four parallel points            | `three-columns`, `four-columns`                   |
| Where things sort on two scales          | `two-by-two`                                      |
| How it works, or what happens when       | `process`, `roadmap`, `title-only` with a diagram |
| The whole argument, or what you ask for  | `executive-summary`, `recommendation`             |
| One sentence, or someone's words         | `statement`, `quote`                              |

A deck opens on `cover` and can close on `closing`; `divider` and `agenda` mark its sections. `tracker`
is the small section name over the title, `lede` one line under it, `footnote` the small print.

## With rows and grids

The section is a column with the pack's margins. Its parts stand under each other: an `eyebrow`, the
`<h1>`, the body, a `foot`. The house style gives them their looks, so a plain page needs few rules:

| Write                                     | It is                                                         |
| ----------------------------------------- | ------------------------------------------------------------- |
| `.eyebrow`, `h1`                          | What the page is, and its point; the title keeps two lines    |
| `h2`, `h3`, `.lead`, `.label`, `.quiet`   | Smaller headings, a lead sentence, small capitals, grey words |
| `.row`, `.col`, `.grid`, `.fill`          | A row, a column, a grid, and what takes the room left over    |
| `.card`, `.band`                          | A pale box, a dark band                                       |
| `.fact` with `<b>` and `<p>`              | One large figure and what it counts                           |
| `.mark` with `good`, `mid`, `bad`, `done` | A colored square; `data-shape` makes it a triangle or diamond |
| `.number`, `.late`, `.accent`, `td.num`   | A number in a circle, late words, accent words, a figure cell |
| `.foot`                                   | The source line at the bottom                                 |

Write the rest as class rules in one `<style>` at the start of the section, and give a class to what
repeats, so one edit changes all of them.

- **CSS that works:** flex and grid with `gap`, `flex`, `align-*`, `justify-*`, `grid-template-*`,
  `grid-column` and `grid-row`; `width`, `height`, their `min-` and `max-`, `margin`, `padding`;
  `position: relative` and `absolute` with `left`, `top`, `right`, `bottom`; `background`, `color`,
  `border` and each side of it, `border-radius`; `font-size`, `font-weight`, `font-style`,
  `line-height`, `letter-spacing`, `text-align`, `text-transform`, `white-space`, `vertical-align`,
  `writing-mode`; `stroke-width` and `stroke-dasharray` on a connector. Selectors are tags, classes and
  ids, as `.a .b`, `.a > .b`, `:first-child` and `:last-child`.
- **What is not used is refused, with what to write instead:** shadows, opacity, transforms, `z-index`
  (later lies on top), `order`, `float`, scripts, and anything from the web.
- **Colors** are the pack's: `var(--text)`, `--muted`, `--accent`, `--structure`, `--background`,
  `--series-1` to `--series-6`, and made from them `--line`, `--pale`, `--good`, `--mid`, `--bad`,
  `--bad-words`, `--bad-pale`, `--on-structure`, `--on-accent` and `--step-1` to `--step-3`, light to
  dark. An exact `#1f4e79` works too, but does not follow the pack.
- **Sizes:** `var(--title)`, `--lede`, `--body`, `--body-sm`, `--read` (11 points, the page's own),
  `--label` (10) and `--small` (9, the source line only). Points and pixels work too: 1pt is 1.33px.
- **Room:** a page holds about 170 to 240 words in 10 to 14 points. Let the body fill the page: put
  `.fill` on what should grow, instead of guessing heights.

<!-- prettier-ignore -->
```html
<section>
  <style>
    .cards { gap: 20px }
    .cards .card { flex: 1; gap: 8px }
  </style>
  <p class="eyebrow">Claims intake</p>
  <h1 id="title">Two of three sites are live, and Denver waits for its data feed</h1>
  <div class="row cards fill">
    <div class="card" id="austin"><h3><span class="mark good"></span> Austin</h3><p>Live since May, 420 claims a day</p></div>
    <div class="card" id="boise"><h3><span class="mark good"></span> Boise</h3><p>Live since July, 260 claims a day</p></div>
    <div class="card" id="denver"><h3><span class="mark bad"></span> Denver</h3><p><b>Four weeks late.</b> The feed is tested on October 6</p></div>
  </div>
  <p class="foot">Source: program office, September 2027 (illustrative)</p>
</section>
```

What makes a dense page easy to read:

- Decide what the eye meets first, second and third. One thing is large or dark, not three.
- Hold to a few left edges that run down the whole page, and to one gap inside groups and a larger one
  between them. Lines and space separate; put a box only around what is different in kind.
- One accent, on what the title is about. Status colors only for status, always with a word.
- The same kind of thing has the same size, weight and place everywhere on the page.
- Rows with the worst or largest first. Figures right-aligned, words left-aligned.
- Cut words until most cells take one line. A page that is short of room has too many words, not too
  large a type.

## Parts

Give an `id` that says what it is to what you will change or join; the others get one. An id stays for
life, since comments point at it. In a rewrite, what says nearly the same keeps its id. Put one part on a line.

- **Text:** `<h1>`, `<p>`, `<div>`, `<ul><li>`, with `<b>`, `<i>`, `<a href>`, `<br>` and `<span>` in it.
- **Table:** `<table>` with `<colgroup><col style="width:30%">`, `<thead>`, `<th>`, `<td>`, `colspan` and
  `rowspan`. Cells take classes and styles (fill, borders, padding, alignment), marks and icons.
- **Chart:** `<chart type="column">` with its rows as CSV inside, the header first, or `data="data/hours.csv"`.
  `type` is column, bar, stackedColumn, stackedBar, percentColumn, percentBar, line, area, combo, pie,
  doughnut, waterfall, funnel, scatter or bubble. Write numbers plain (1900). `exhibit` is its title with
  the period, `source` where it is from, `units` such as $m or %, `labels` puts the values on it,
  `highlight="Q4"` colors what the title is about, a row or a whole series (`Q3|Q4` for two), `sort` is descending or ascending.
  - A waterfall takes one series of changes, and the word `total` where a bar shows the sum so far.
  - A scatter takes a name, the number across and the number up; a bubble the size as well. The header
    names the axes, and `labels` puts the names on the points.
  - `targets='[{"value":1500,"label":"Plan"}]'` draws lines across. `growth='[{"from":"Q1","to":"Q4"}]'`
    draws an arrow with the change worked out from the data, so do not type it in.
  - In a combo the line has a scale of its own where its values are of another size; `second-scale` (true
    or false) says so yourself, and `line-units` what they count.
- **Picture:** `<img src="assets/plan.png" alt="…">`, a file in the deck folder; `data-fit` is contain or
  cover. **Icon:** `<span data-icon="shield-check"></span>`, a Lucide name.
- **Shape:** `data-shape` on a `<div>`: rounded, circle, triangle, triangle-down, diamond, pentagon, arrow,
  chevron, rightArrow, leftArrow, upArrow, downArrow, plus, dash.
- **Connector:** `<connector from="a" to="b" label="Yes">` follows what it joins, straight or with
  bends. `arrow` is end, start, both or none, `data-route` straight or elbow, `from-side` and `to-side` top,
  right, bottom or left. `from="120 300"` is a point.
- **Diagram:** drawn from code; see `/deck-canvas:diagram`. On a page of rows, first write
  `<diagram id="flow" class="fill">` where it goes, then `draw` it by that id.
- **What is missing:** `<p data-waiting>Q3 hours from the time study</p>` shows a box that says so.
- **Facts:** where the deck folder has a `facts.json` (`{"hours_saved": {"value": 1900, "unit": "hours"}}`),
  `{{fact:hours_saved}}` in text, cells, charts and notes shows the value, and every slide follows the file.
- **Steps:** `data-step="1"` is the click a part appears on, and `data-transition="fade"` on the section how
  the slide comes in (fade, push or none). Only for a deck that is presented, and few.

A part someone dragged away has `data-moved="x y w h"`; `data-box` is the same on a slide with a layout.
Keep both as they are. `arrange` moves parts, and `put_back` returns them.

## Change a slide

- A few words or one style: `edit_slide` with `edits`, each `old` found once in what `read_slide` gave.
- A part: `edit_slide` with `html`, the whole element with its id. New ones go `into`, `before` or
  `after` another. `remove` takes parts out.
- The same change on many parts or slides: change the class rule, or use `restyle`.
- Places, gaps and order: `arrange`.
- `undo_change` takes back your last change.

The answer says where each part is drawn, `id x,y WxH`, with `room` for the height left under its words:
below zero they run over. Fix what `problems` lists before you go on.

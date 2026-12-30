---
name: diagram
description: >-
  Draw or change a diagram on a slide as native, editable shapes: process flow, swimlane,
  architecture, tree or org chart, 2x2, pillars, value chain, roadmap, timeline, funnel or operating
  model. Use when a slide needs a drawing rather than a chart, or on /deck-canvas:diagram.
argument-hint: '[deck and slide] [what to draw]'
---

# Draw a diagram

Load the `deck-canvas` skill first if it is not loaded.

The request: $ARGUMENTS

A diagram shows how things relate: order, ownership, structure. If it shows quantities, use a chart.
If it is a list in boxes, use text or a table.

## How it works

You write a small drawing module and pass it to `draw {path, slide, element, zone, source}`. The engine
checks it, draws it on the canvas, and exports every part as a native PowerPoint shape. On a page of
rows and grids there is no `zone`: write `<diagram id="flow">` where it goes first, then `draw` it by
that id. A swimlane has a recipe of its own in the `deck-canvas` skill, `pages/swimlane.md`.

```jsx
const TOP = 60;

export default function Handoff({ tokens }) {
  return (
    <svg viewBox="0 0 800 200">
      <g id="intake" anchor="Intake">
        <rect x={20} y={TOP} width={240} height={80} rx={8} fill={tokens.accent} />
        <text
          id="intake-label"
          x={140}
          y={TOP + 46}
          textAnchor="middle"
          fontSize={20}
          fontWeight="bold"
          fill={tokens.background}
        >
          Intake
        </text>
      </g>
      <g id="handoff" anchor="Hand-off to review">
        <line
          x1={260}
          y1={TOP + 40}
          x2={534}
          y2={TOP + 40}
          stroke={tokens.muted}
          strokeWidth={2}
          markerEnd="arrow"
        />
      </g>
      <g id="review" anchor="Review">
        <rect
          x={540}
          y={TOP}
          width={240}
          height={80}
          rx={8}
          fill="none"
          stroke={tokens.structure}
          strokeWidth={2}
        />
        <text
          id="review-label"
          x={660}
          y={TOP + 46}
          textAnchor="middle"
          fontSize={20}
          fontWeight="bold"
        >
          Review
        </text>
      </g>
    </svg>
  );
}
```

- **Parts.** Every child of the `<svg>` is a `<g id anchor>`: a named part with its shape and its label
  inside, so the two move together and a comment can point at "Intake".
- **Shapes.** rect, ellipse, circle, line, polyline, polygon, and path with M L H V C Q Z. No gradients,
  shadows, pictures, `<style>` or `<defs>`.
- **Labels.** `<text id>` with a literal id. `{"\n"}` breaks a line; nothing wraps by itself. `y` is the
  baseline of the first line.
- **Colors** come from `tokens`: text, muted, accent, structure, background, series1 to series6.
- **Values** are literals, `const` names, `rows[r][c]` from the `rows` CSV, and + - * /. There are no loops
  and no function calls: write each part out.

## Get the size right

Use 100 units to the inch of the zone, so sizes mean something: `main` is 1213 by 470 on `exhibit`, 1213
by 520 on `title-only` and 810 by 470 on `exhibit-rail`. Then `fontSize` 20 is about 14 points, 17 is 12
and 14 is 10. Keep labels at 17 or more, and nothing below 14.

A label takes about 0.55 times its `fontSize` a character, and a little more in bold. Work out the width
before you place it, and leave 12 units inside a box on each side.

## Make it read

- Put positions in `const` names (`COL`, `ROW`, `BOX_W`), so everything lines up and moves together.
- One accent for the part the title is about; the rest in outline or a quiet fill.
- Arrows run left to right or top to bottom, end at the edge of a box, and never cross a label.
- Five to nine parts. More than that needs two slides or a table.
- Use the words the deck uses for each thing.

`references/patterns.md` has a worked module or the geometry for each common pattern. Start from the
nearest one.

## Look, then change little

1. `look {path, slide, element}` after every write. Check for labels past their box, touching lines and
   uneven gaps.
2. If the check fails, the slide does not change, and the problems come back by line. Fix them with
   `edit_drawing` and `draft: true`.
3. For a small change, use `edit_drawing`: `labels` for words, `edits` for a quoted piece of code. Draw
   it again only for a new layout, and keep the ids of the parts that stay, since the person's comments
   point at them.
4. Labels the person typed over are theirs. Read the module in `diagrams/` before you change it.

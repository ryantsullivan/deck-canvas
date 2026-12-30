# The files of a pack

Every pack is read over the neutral one, so write only what differs. `pack.json` is the only file a pack
needs. Problems come back all at once, in plain sentences.

## pack.json

```json
{
  "deckPack": 1,
  "name": "larkspur",
  "label": "Larkspur Mutual",
  "version": "1.0.0",
  "fonts": { "heading": "Lark Serif", "body": "Inter" },
  "sizes": { "title": 28 },
  "roles": { "title": { "bold": false, "color": "structure" } },
  "density": { "words": 120, "bold": [0, 0.2], "titleLines": 2 },
  "layouts": [
    {
      "name": "exhibit-band",
      "label": "Exhibit with takeaway",
      "use": "One chart or table, with what it means in a band at the foot.",
      "zones": [
        { "name": "title", "role": "title", "rect": [0.6, 0.45, 12.13, 0.95] },
        { "name": "main", "role": "body", "rect": [0.6, 2.0, 12.13, 3.75] },
        { "name": "band", "role": "callout", "rect": [0.6, 5.95, 12.13, 0.75] }
      ]
    }
  ]
}
```

- `name` is lowercase letters, digits and hyphens. Decks record it, so do not change it later.
- `sizes` are in points: title, lede, body, body-sm, chart, small, statement and cover-title.
- `roles` say how each kind of text looks: `font` (heading or body), `size`, `color`, `bold`, `align` and
  `anchor`. `color` is a name from `tokens.json`, never a hex value.
- `density`: `words` is the most a content slide holds, `pageWords` the most a page of rows and grids holds, `bold` the least and most share of bold words, and
  `titleLines` the most lines of a title.
- `rect` is `[x, y, width, height]` in inches on a page of 13.33 by 7.5. Zones do not overlap.
- Leave `layouts` out to use the neutral ones. A pack that names some replaces them all, and is lent
  `cover`, `title-only` and `blank` where it has none.
- Use the common zone names (`title`, `lede`, `main`, `left`, `right`, `rail`, `band`, `tracker`,
  `footnote`), so content keeps its place when a deck changes pack.
- `"plain": true` marks a layout without an action title, such as a cover, which the content checks skip.

## tokens.json

```json
{
  "color": {
    "$type": "color",
    "text": { "$value": "#26212b" },
    "muted": { "$value": "#6a6272" },
    "accent": { "$value": "#5b3a86" },
    "structure": { "$value": "#3b2a55" },
    "background": { "$value": "#fdfcfa" },
    "series": { "1": { "$value": "#5b3a86" }, "2": { "$value": "#3f7f6b" } }
  }
}
```

`structure` is for rules, boxes and connectors. `series` are the chart colors in order, and replace the
neutral ones as a whole. Text and `muted` have to read clearly on `background`.

## rules.json

```json
{
  "lock": true,
  "titleWords": 14,
  "phrases": ["claims journey"],
  "allow": ["deep dive"],
  "terms": [{ "say": "Lark Claims", "not": ["LarkClaims", "claims portal"] }],
  "finishes": ["shadow", "glow", "gradient", "bevel", "reflection"],
  "shapes": ["roundRect"]
}
```

Every key is optional. `phrases` adds to the filler that is flagged everywhere, and `allow` takes from
it. `finishes` replaces the neutral list, which is shadow, glow, gradient, bevel and reflection: keep those
and add to them, or leave the key out. With `lock`, a
color, size, font, finish or shape from outside the pack is an error and blocks approval; without it,
a warning or a note.

## reviewer.md

Plain sentences for whoever reviews a deck, up to 8,000 characters. `read_pack` returns it as
`reviewer`, and the deck-reviewer agent applies it.

## fonts/ and template.pptx

`fonts/` holds `.ttf` or `.otf` files of the families `pack.json` names. `template.pptx` is what a
PowerPoint export starts from: a slide goes on the template's layout with the `label` or name of its own.

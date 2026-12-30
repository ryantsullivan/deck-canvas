# Brand packs

A brand pack supplies everything visual about a deck: its colours, fonts, type scale and layouts, and
the targets check holds slides to. The code never names a brand. The neutral pack in `packs/neutral/`
ships with the plugin, and every other pack is read over it, so a pack names only what it changes.

## Where packs are found

A pack is a folder with a `pack.json`, and beside it an optional `tokens.json` and `fonts/`. The engine
looks for packs when it starts, in this order; where two have one name, the later one wins:

1. The packs that ship with the plugin.
2. The brand kits installed as plugins, found the way
   [KITS.md](../vendor/canvas-design/docs/KITS.md) describes, or the kit named by the
   `DECK_CANVAS_KIT_PATH` or `CANVAS_KIT_PATH` setting. A kit's `canvases.deck` folder is its pack; the
   kit's `id`, `label` and `version` name it, whatever its `pack.json` says. The kit's light and base
   tokens go over the neutral pack first, so a kit without that folder works too.
3. The project's own `packs/` folder.
4. The folders the `DECK_CANVAS_PACKS` setting lists, separated the way `PATH` is. Each is a pack
   folder or holds several.

A pack that is added or changed in the last two is there the next time packs are read or listed; the
rest are read when the engine starts.

A design system folder (`README.md`, `tokens.json` or `tokens.css`, `fonts/`, and whatever else it has)
can stand where a pack folder can. Without a `pack.json`, its colours and fonts are found by their usual
names, such as `foreground`, `primary` and `font.body`, and go over the neutral pack, and the pack is
named after the folder. Colours it does not name, such as those of charts, are made from the ones it
does. A `pack.json` in the folder goes over that look and says more.

`deck.json` names the deck's pack, and a deck whose pack is not installed is
drawn in the neutral one, with a note that says so. `examples/packs/larkspur` is a small example.

`deck.json` also records the version of the pack the deck was built on. When another version is
installed, `check` says so, and `set_pack` records the new one once the slides have been looked over.
`set_pack` also moves a deck to another pack, and `read_pack` without a deck lists the installed ones.

`fonts/` holds the TrueType or OpenType files of the families the pack names; PowerPoint and decks do
not read `.woff2`, so a kit for decks ships both kinds. The canvas, pictures,
PDF and HTML all draw with them, and text is measured on them, so a line breaks in the same place
everywhere, PowerPoint included. Text in a family without a file is measured and drawn in Inter, and
`read_pack` says so. A family is the same in every deck: when two packs ship different files of one, the
neutral pack's are used, or else those of the first pack by name, and the engine says so when it starts.
Only ship fonts whose licence allows it.

## Drafting a pack from a PowerPoint file

`draft_pack` reads a `.pptx` or `.potx`, such as a company template or a past deck, and writes
`packs/<name>/` in the project: `tokens.json` with the theme's colours, `pack.json` with its fonts, title
style and layouts, and `template.pptx`, which is the file without its slides. The draft works at once. It
cannot know when to pick a layout, how dense slides should be or what the brand rules out, so finish it
by hand. A file whose slides are of another size gives everything but the template.

## tokens.json

Colours by role, in the [DTCG](https://www.designtokens.org/) shape the design system uses. Each is
a CSS colour: `#rrggbb`, `rgb()`, `hsl()` or `oklch()`. Slides are opaque, so a translucent
colour of a role is mixed with the page.

```json
{
  "color": {
    "$type": "color",
    "accent": { "$value": "#7a3e9d" },
    "series": { "1": { "$value": "#7a3e9d" }, "2": { "$value": "#c9a9dd" } }
  }
}
```

The roles are `text`, `muted`, `accent`, `structure` (rules, boxes and connectors) and `background`.
`series` holds the chart colours, numbered from 1, and replaces the neutral ones as a whole.

## pack.json

```json
{
  "deckPack": 1,
  "name": "larkspur",
  "label": "Larkspur Mutual",
  "version": "2.1.0",
  "fonts": { "heading": "Lark Serif", "body": "Inter" },
  "sizes": { "title": 28 },
  "roles": { "title": { "bold": false, "color": "structure" } },
  "density": { "words": 180, "pageWords": 240, "bold": [0.1, 0.25], "titleLines": 2 },
  "house": { "titleWeight": 400, "titleSpacing": -0.01 }
}
```

| Field      | What it is                                                                                                                                                                                                                                                                       |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `deckPack` | The format version, `1`. Required.                                                                                                                                                                                                                                               |
| `name`     | Lowercase letters, digits and hyphens. A deck records it. Required.                                                                                                                                                                                                              |
| `label`    | The name people see.                                                                                                                                                                                                                                                             |
| `version`  | The pack's version, which each deck records too.                                                                                                                                                                                                                                 |
| `page`     | The page in inches. Only 13.333 by 7.5 for now.                                                                                                                                                                                                                                  |
| `fonts`    | The `heading` and `body` font families.                                                                                                                                                                                                                                          |
| `sizes`    | The type scale in points, by token. A pack changes the neutral sizes and can add its own.                                                                                                                                                                                        |
| `roles`    | How each kind of text looks: `font` (`heading` or `body`), `size` (a token or points), `color` (a token), `bold`, `align` and `anchor`. Changed key by key.                                                                                                                      |
| `density`  | `words` is the most a content slide holds, `pageWords` the most a page of rows and grids holds (240), `bold` the least and most share of bold words, and `titleLines` the most lines in a title.                                                                                 |
| `house`    | How the title of a page of rows and grids is set: `titleWeight` from 100 to 900, and `titleSpacing`, the room between letters as a share of the size.                                                                                                                            |
| `frames`   | Zones that several layouts share, by name.                                                                                                                                                                                                                                       |
| `layouts`  | The layout catalog. A pack with layouts of its own replaces the neutral ones, except that `cover`, `title-only` and `blank` are lent to a pack that lacks them. A `cover` of its own has a zone named `title`, and a `title-only` has `title` and `main`, which new slides fill. |

The role `points` is the body of the Title and body layout, in 18 points. It follows what a pack says of `body`,
unless the pack has `points` too.

A layout is a grid of named zones on the page:

```json
{
  "name": "exhibit-band",
  "label": "Exhibit with takeaway",
  "use": "One exhibit, with its takeaway in a band at the foot.",
  "frame": "content",
  "zones": [
    { "name": "main", "role": "body", "rect": [0.6, 2.0, 12.13, 3.75] },
    { "name": "band", "role": "callout", "rect": [0.6, 5.95, 12.13, 0.75] }
  ]
}
```

`use` tells Claude when to pick the layout. `rect` is `[x, y, width, height]` in inches. `frame` adds
the zones of a frame, and a zone of the layout's own replaces the frame's zone of the same name.
`plain` marks a layout with no action title or body, such as a cover, which the content checks skip.
Zone names are for Claude and the canvas; keep the common ones (`title`, `lede`, `main`, `rail`,
`band`, `tracker`, `footnote`), so that a slide keeps its content when its deck changes pack.

Every problem in the two files is reported at once, as plain sentences.

## rules.json

What check holds a deck to beyond the density targets. Every key is optional.

```json
{
  "lock": true,
  "titleWords": 14,
  "phrases": ["claims journey"],
  "allow": ["deep dive"],
  "terms": [{ "say": "Lark Claims", "not": ["LarkClaims", "Lark claims"] }],
  "finishes": ["shadow", "gradient"],
  "shapes": ["roundRect"]
}
```

| Key          | What it does                                                                                                                           |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------- |
| `lock`       | A colour, size, font, finish or shape from outside the pack is an error, which blocks approval. Without it, it is a warning or a note. |
| `titleWords` | Most words in an action title.                                                                                                         |
| `phrases`    | Filler phrases to flag, added to the neutral pack's.                                                                                   |
| `allow`      | Neutral phrases this brand does say.                                                                                                   |
| `terms`      | Words with one right way to write them: `say`, and the other spellings in `not`.                                                       |
| `finishes`   | Finishes the brand does not use, by their name in an element's `style`. Replaces the neutral list.                                     |
| `shapes`     | Shapes the brand does not use.                                                                                                         |

`reviewer.md` holds what no rule can check, in plain sentences for whoever reviews a deck: "Is the ask
on the first page?". `read_pack` returns it with the rules.

## template.pptx

The PowerPoint file an export starts from. Its masters, layouts, theme and the pictures they use go
into the exported file as they are, and the slides in it are left out. Without one, the export writes a
master and a layout for each of the pack's layouts.

- A slide goes on the template's layout with the label or name of its own; case and punctuation do not
  count. Give the layouts of `pack.json` the names the template uses.
- A text in a zone fills the template's placeholder in the same place, and the title fills the title.
  A slide whose layout has no match goes on one with its title in the same place. Only the title is a
  placeholder there, and the export says so.
- The template has to have slides of 13.33 by 7.5 inches. One that cannot be used is left out, and the
  export says why.
- Slides show the number and the footer of their layout, where it has them. A date is left out.
- Where the pack's text could not be read on the background of a layout, the slide keeps its own
  background, and the export says so.
- With the standard fonts, the text on its masters and layouts is in Arial too.
- Notes in its pictures, such as where they were made, are taken out. A template that still holds a path
  on this machine, a key or a token is left out, as nothing in an export may.
- The canvas and the other exports do not draw what is on the template's master, such as a logotype.

Write the drawing as a fenced `svg` block in the reply. The app shows it on the chat's own
background, at the width of the text, with no card around it.

**Plan first.** Decide the one thing the drawing must show, then draw only what shows it. Two
simple drawings beat one crowded one. If a sentence or a table says it as well, do not draw.

**Canvas**
- `viewBox="0 0 680 H"`, with `H` only as tall as the content, at most 480. Give no `width` or `height`.
- Never paint a background, a panel or a border around the whole drawing.
- First child: `<title>` with a short name of what it shows.
- Keep 8 units clear at each edge, labels included.

**Colors.** Use only these, each with its fallback, so the drawing follows the user's theme:

| Use | Value |
|---|---|
| Main text and outlines | `currentColor` |
| Secondary text, neutral parts | `var(--muted,#8c8c8c)` |
| Thin borders and guides | `var(--line,#777777)` |
| Neutral filled shapes | `var(--panel,#80808033)` |
| Meaning | `var(--red,#e0675a)` `var(--yellow,#dda52f)` `var(--green,#3fa877)` `var(--blue,#5b9bd8)` |

- A color means one thing, and the same thing in every drawing of the reply. Two or three are
  usually enough. Never tell parts apart by color alone: label them.
- For a soft fill, use a color with `fill-opacity` from .15 to .4 and outline it in the same color.
- Text is `currentColor` or muted, never on top of a strong fill. No gradients, shadows or glows.

**Text**
- `font-family="system-ui, sans-serif"` on the `<svg>`. Labels 13, never under 12, weight 500
  for names. Sentence case, one to four words.
- Text does not wrap. Allow about 7 units a character at size 13, and check that each label
  fits and crosses no line or other label.
- Put a label next to its part, not in a legend. Line up labels of the same kind.
- Put titles, captions and explanations in the reply, before or after the block, not in the drawing.

**Shape**
- Lines 1.5 wide, 2 for the main outline, `stroke-linecap="round"`. Rounded corners 4 to 8.
- Lay out on a grid: work out centers first, repeat the same size and gap, align baselines.
  For three columns use centers 120, 340 and 560.
- Compute positions, do not guess them. Lines end exactly on the point they belong to.
  Quantities are to scale: area for amounts of light or material, length for counts.
- Get the physics right: which way things move, where rays meet, what is in front.
- Draw things as simple solid shapes that read at a glance. Use `<defs>` and `<use>` for repeats
  and a `<marker>` for arrowheads.

**Not allowed:** `<script>`, `<foreignObject>`, `<image>`, `<a>` and external links.

**Before you send it,** go through the coordinates once: anything outside the viewBox, any
overlapping labels, any line that stops short, any color not in the table? Fix it first.

Example, showing how much light each aperture lets in. Radius halves, so area is a quarter:

```svg
<svg viewBox="0 0 680 220" font-family="system-ui, sans-serif" font-size="13" text-anchor="middle">
  <title>Aperture sizes</title>
  <g fill="var(--panel,#80808033)" stroke="var(--line,#777777)" stroke-width="1.5">
    <circle cx="120" cy="86" r="76"/><circle cx="340" cy="86" r="76"/><circle cx="560" cy="86" r="76"/>
  </g>
  <g fill="var(--yellow,#dda52f)">
    <circle cx="120" cy="86" r="64"/><circle cx="340" cy="86" r="32"/><circle cx="560" cy="86" r="16"/>
  </g>
  <g fill="currentColor" font-weight="500">
    <text x="120" y="190">f/2</text><text x="340" y="190">f/4</text><text x="560" y="190">f/8</text>
  </g>
  <g fill="var(--muted,#8c8c8c)">
    <text x="120" y="210">100% of the light</text><text x="340" y="210">25%</text><text x="560" y="210">6.25%</text>
  </g>
</svg>
```

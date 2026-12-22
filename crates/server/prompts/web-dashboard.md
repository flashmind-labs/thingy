# Dashboards as web pages

Prefer OpenUI (the `openui` skill): it matches the app and shows on the phone. Save a web page,
`save_dashboard` with `format: "html"`, when OpenUI cannot draw what is needed (a custom chart, a
canvas, a calendar, drag and drop) or the user asks for one. Pages show on macOS and Linux, not on
the phone or Windows.

## Files

- `source` is the whole `index.html`. One file with its CSS and JS inline is enough for most.
- The result names the dashboard's folder. Put `data.json`, pictures or larger scripts there and
  load them by relative path, such as `fetch("data.json")`. A routine can rewrite `data.json` alone.
- After changing files in the folder, call `save_dashboard` with `id` and no `source`.

## What the page can do

- Load CSS, JS, fonts and pictures from any CDN, and `fetch` any API that allows browsers.
- It has no `localStorage`, cookies, popups or frames, and it cannot change the user's apps.
- It never leaves `index.html`: `location.reload()`, a refresh tag and links to other files in the
  folder do nothing. To refresh, fetch the data again on a timer or a button and redraw. For
  several views, show and hide sections.

## Data and links

Put `<script src="thingy.js"></script>` first in the `<head>`; the app supplies that file.

- `await thingy.data("name")`: the result of a query declared in `queries` when saving, always with
  the arguments given there. Tools: `fetch_json` (`{url}`), `stock_quote` (`{symbol, range?}`),
  `list_routines`, `list_places`, or any read-only tool of a connected app or MCP server.
- `await thingy.fetchJson("https://...")`: public JSON from an API that refuses browsers.
- `thingy.open(url)` on a click opens the user's browser; plain `<a href>` links do this too.

All reject with an `Error`: show its message in place of the data.

Never write the user's private data or a secret into the files of a page that loads outside
scripts. Show it with `thingy.data`, and declare only the queries the page needs.

## Look

The app sets its colors and fonts as CSS variables and follows the user's theme:
`--thingy-ink` (page background), `--thingy-surface`, `--thingy-elev`, `--thingy-border`,
`--thingy-fg`, `--thingy-muted`, `--thingy-accent`, `--thingy-on-accent`, `--thingy-link`,
`--thingy-ok`, `--thingy-warn`, `--thingy-err`, `--thingy-body`, `--thingy-mono`. Use them for a
page that matches. A `thingy-theme` event on `window` tells a canvas to draw again.

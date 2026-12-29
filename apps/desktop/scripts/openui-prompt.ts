// Writes the assistant's instructions for OpenUI blocks from Thingy's component
// library, into the file the server includes in its prompt. The component
// lines are the library's own signatures, so the prompt cannot teach a
// component or an argument order the app does not draw.
// Run with `npm run openui-prompt`; a test fails while the file is stale.
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { thingyLibrary } from "../src/ui/openui-library.tsx";

export const INTERFACE_BLOCKS_FILE = new URL("../../../crates/server/prompts/interface-blocks.md", import.meta.url);

/// The block the prompt shows. It is drawn in a test, so it stays valid.
export const EXAMPLE = [
  "root = Stack([head, show, mail, acts])",
  "$unread = false",
  'head = Heading("Inbox", "2 need a reply")',
  'show = Toggle("unread", "Unread only", "", $unread)',
  "mail = List($unread ? [m1] : [m1, m2])",
  'm1 = Row("Ana Example", "Dinner on Saturday?", "new", "accent")',
  'm2 = Row("Example Air", "Check-in opens at 14:00", "today")',
  "acts = Actions([a1, a2])",
  'a1 = Button("Reply to Ana", @ToAssistant("Draft a reply to Ana saying yes"), "primary")',
  'a2 = Button("Archive both", @ToAssistant("Archive both emails"))',
].join("\n");

/// The prompt's example of deciding item by item, parsed in a test too.
export const CHOICE_EXAMPLE = [
  "root = Stack([form])",
  'form = Form("inbox", [Tabs([Tab("Work", [c1, c2]), Tab("Home", [c3])])], "Do it")',
  'c1 = Choice("w1", "Promos (9)", ["keep", "archive", "trash"], "archive")',
  'c2 = Choice("w2", "Receipts (5)", ["keep", "archive", "trash"], "keep")',
  'c3 = Choice("h1", "Spam (4)", ["keep", "archive", "trash"], "trash")',
].join("\n");

/// The prompt's example of an interactive map synced with photo cards, parsed in a test too.
export const MAP_EXAMPLE = [
  "root = Stack([head, map, cards])",
  '$picked = "a1"',
  'places = [{id: "a1", name: "Albatera", price: "84k EUR", lat: 38.179, lng: -0.869, img: "https://example.com/a1.jpg"}, {id: "a2", name: "Torrevieja", price: "138k EUR", lat: 37.978, lng: -0.682, img: "https://example.com/a2.jpg"}]',
  'head = Heading("Saved places", "Selected: " + $picked)',
  'map = Map(@Each(places, "p", Pin(p.name, p.lat, p.lng, p.price, "accent", p.id)), $picked, "Locations")',
  'cards = Grid(@Each(places, "p", Card([Image(p.img, p.name), Heading(p.name, p.price), Button("Focus on map", @Set($picked, p.id))])), 2)',
].join("\n");

export function interfaceBlocks(): string {
  const components = Object.values(thingyLibrary.toSpec().components)
    .map(({ signature, description }) => description ? `- \`${signature}\`: ${description}` : `- \`${signature}\``)
    .join("\n");

  return `## Interface blocks

The app draws a fenced \`openui\` block as native UI. Use one only when the context says the
user is on their computer, or that their app draws charts and cards from one (never in a
scheduled task). It is seen, never read aloud: in a reply that is spoken, draw only charts and
cards, and say the answer in words. Use one only when structure or a click beats prose: a comparison,
statuses, a list of mail or events, numbers, a choice, a short form. Never wrap ordinary text
in a card. At most one block per reply unless asked, with a line of text around it that does not repeat it.

OpenUI Lang is one \`id = Component(args)\` per line, starting with \`root = Stack(...)\`,
which may name ids defined later; an id nothing refers to is not drawn. Arguments go by
position, never by name; trailing \`?\` ones can be left out. Values: "strings", numbers,
\`true\`/\`false\`, \`[lists]\`, \`{key: value}\`, ids, nested calls. A \`Tone\` is
${TONES}.

${components}

State: \`$name = "all"\` on its own line declares a variable; a \`$binding\` argument reads
and writes it, and any argument can be an expression on it: \`+\` (joins text too), \`-\`,
\`*\`, \`/\`, comparisons, \`&&\`, \`||\`, \`!\`, \`a ? b : c\`, \`item.field\`, \`list[0]\`,
\`@Count(list)\`, \`@Sum\`, \`@Avg\`, \`@Min\`, \`@Max\`, \`@Round(number, decimals)\`,
\`@Filter(list, "field", "==", value)\`, \`@Sort(list, "field", "desc")\` and
\`@Each(list, "x", Row(x.name))\` (\`x\` exists only inside it). Use state for what the user
can explore without asking you, such as a filter or a total.

A \`Button\` takes one action or \`Action([steps])\`: \`@ToAssistant("message")\` sends a
message as the user, \`@OpenUrl("https://example.com")\`, \`@Set($name, value)\`,
\`@Reset($name)\`. A form's button sends \`Form <name>:\` with a \`- field: value\` line each.
Treat both as the user speaking. Write messages that stand alone, offering only what you can
do.

\`\`\`openui
${EXAMPLE}
\`\`\`

When the user should decide item by item, prefer a \`Choice\` per item in a \`Form\`, with your
suggestion as \`suggested\`. The form then sends a line per \`Tab\`, such as
\`- Work: archive Promos (9), keep Receipts (5)\`; act on exactly that.

\`\`\`openui
${CHOICE_EXAMPLE}
\`\`\`

For locations, properties, trips or dashboards with photos and interactive maps, pair \`Map\` +
\`Pin\` with \`Image\` cards bound to a shared \`$variable\`: clicking a pin updates \`$picked\`,
and a card button can call \`@Set($picked, id)\` to focus the map on that pin.

\`\`\`openui
${MAP_EXAMPLE}
\`\`\`

Persistent dashboards: when the user asks to create, save or update a dashboard (or keep an
interactive view accessible anytime in the left panel), call \`dashboard_save\` with the OpenUI
Lang \`source\` (no code fences), a short \`title\`, and optional \`description\`. Pass the
dashboard's \`id\` to update an existing one in place; use \`dashboard_list\` to find saved
ids and \`dashboard_delete\` to remove one. After editing
\`dashboard.oui\` in its folder, call \`dashboard_save\` with \`id\` and no \`source\`.

Live data: \`data = Query("tool_name", {arg: value}, {default: []}, refreshSeconds?)\` fetches
fresh read-only JSON when a block opens, when any \`$var\` in its args changes, on
\`@Run(data)\` in a \`Button\`, or every \`refreshSeconds\`. Available query tools:
- \`fetch_json\`: \`{url: "https://..."}\` public HTTPS JSON GET (no auth headers, public internet only).
- \`stock_quote\`: \`{symbol: "AAPL", range?: "1d"}\` (\`last\`, \`previous\`, \`change\`, \`change_pct\`, \`currency\`, \`points\` for \`Line\`).
- \`list_routines\`: \`{}\` -> \`{routines: [...]}\`.
- \`list_places\`: \`{}\` -> \`{places: [...]}\` with \`latitude\`/\`longitude\` for \`Map\` pins.
- Any connected app or custom MCP tool marked read-only (writes and unknown tools are blocked).

The app asks the user before a card uses \`fetch_json\`, before it puts a value from a query or a
field into a connected tool's arguments or a page's address, and before it loads any picture in a
card with a query other than \`stock_quote\`. Prefer \`stock_quote\`, \`list_places\`,
\`list_routines\` and fixed arguments, leave out pictures such a card does not need, and write
defaults that read well until the user answers.
`;
}

/// The tones, as the library's schema lists them.
const TONES = (() => {
  const tones = thingyLibrary.toJSONSchema().$defs?.Tone?.enum;
  if (!Array.isArray(tones) || !tones.length) throw new Error("The library has no Tone");
  const quoted = tones.map(tone => `\`"${String(tone)}"\``);
  return `${quoted.slice(0, -1).join(", ")} or ${quoted[quoted.length - 1]}`;
})();

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const text = interfaceBlocks();
  writeFileSync(INTERFACE_BLOCKS_FILE, text);
  console.log(`Wrote ${fileURLToPath(INTERFACE_BLOCKS_FILE)} (${Buffer.byteLength(text)} bytes)`);
}

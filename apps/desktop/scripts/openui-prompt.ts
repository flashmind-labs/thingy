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

export function interfaceBlocks(): string {
  const components = Object.values(thingyLibrary.toSpec().components)
    .map(({ signature, description }) => description ? `- \`${signature}\`: ${description}` : `- \`${signature}\``)
    .join("\n");

  return `## Interface blocks

The computer app draws a fenced \`openui\` block as native UI: cards, lists, numbers,
buttons and forms. Use one only when the context says the user is writing from their
computer, never in a scheduled task or a reply that is read aloud. Use it when structure
or a click beats prose: a comparison, statuses, a list of items such as mail or events,
numbers, a choice the user picks from, a short form. Keep conversation and short answers
as prose, and never wrap ordinary text in a card to decorate it. One block per reply at
most unless asked. Keep the text around it to a line and do not repeat what the block
shows.

A block is OpenUI Lang, one statement per line: \`id = Component(args)\`. Start with
\`root = Stack(...)\`: it is what shows, and it may name ids defined on later lines. An id
that nothing refers to is not drawn. Arguments go by position, never by name, and
trailing ones marked \`?\` can be left out: strings in double quotes, numbers, \`true\` or
\`false\`, \`[lists]\`, \`{key: value}\` objects, ids, nested calls. A \`Tone\` is
${TONES}.

${components}

State: \`$name = "all"\` on its own line declares a variable. An argument typed
\`$binding\` reads and writes the variable it is given, and any argument can be an
expression that follows one: \`+\` (also joins text), \`-\`, \`*\`, \`/\`, comparisons,
\`&&\`, \`||\`, \`!\`, \`a ? b : c\`, \`item.field\`, \`list[0]\`. Functions:
\`@Count(list)\`, \`@Sum(numbers)\`, \`@Avg\`, \`@Min\`, \`@Max\`,
\`@Round(number, decimals)\`, \`@Filter(list, "field", "==", value)\`,
\`@Sort(list, "field", "desc")\` and \`@Each(list, "x", Row(x.name))\`, whose \`x\`
exists only inside that call. Use state for what the user can explore without asking
you again, such as a filter or a total.

Actions: a \`Button\` takes one step, or \`Action([steps])\` to run several in order.
\`@ToAssistant("message")\` sends the message as the user's next message,
\`@OpenUrl("https://example.com")\` opens a web page, \`@Set($name, value)\` and
\`@Reset($name)\` change state. A form's button sends \`Form <name>:\` with a
\`- field: value\` line each. Treat both as the user saying it. Write a message so it
stands alone, and only offer what you can do.

\`\`\`openui
${EXAMPLE}
\`\`\`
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

// Writes the golden parse results the Rust port is tested against, from the
// OpenUI Lang runtime the desktop ships and Thingy's own component library.
// Run from apps/desktop after `npm ci --ignore-scripts`:
//   DO_NOT_TRACK=1 node --import ./tests/ts.mjs ../../crates/openui/tests/goldens/generate.ts
import { readdirSync, readFileSync, writeFileSync } from "node:fs";

const here = new URL("./", import.meta.url);
const desktop = new URL("../../../../apps/desktop/", import.meta.url);
const { thingyLibrary } = await import(new URL("src/ui/openui-library.tsx", desktop).href);
const core = await import(new URL("node_modules/@openuidev/lang-core/dist/index.mjs", desktop).href);

const schema = thingyLibrary.toJSONSchema();
writeFileSync(new URL("schema.json", here), JSON.stringify(schema, null, 1) + "\n");

/// Where a program is cut off: after each line, before each newline, inside the
/// first string of a line, after an `@` and after a `$name`.
function cuts(source: string): number[] {
  const at = new Set<number>();
  for (let i = 0; i < source.length; i++) {
    const c = source[i];
    if (c === "\n") { at.add(i); at.add(i + 1); }
    if (c === "@") at.add(i + 1);
    if (c === "$") {
      let end = i + 1;
      while (end < source.length && /\w/.test(source[end])) end++;
      at.add(end);
    }
  }
  let lineStart = 0;
  for (const line of source.split("\n")) {
    const quote = line.indexOf('"');
    if (quote >= 0) at.add(lineStart + Math.min(line.length, quote + 3));
    lineStart += line.length + 1;
  }
  return [...at].filter(n => n > 0 && n < source.length).sort((a, b) => a - b);
}

const corpus = new URL("../corpus/", import.meta.url);
const names = readdirSync(corpus).filter(name => name.endsWith(".oui")).sort();
const parser = core.createParser(schema, thingyLibrary.root);

for (const name of names) {
  const source = readFileSync(new URL(name, corpus), "utf8");
  const goldens = [...cuts(source), source.length].map(end => {
    const text = source.slice(0, end);
    const { root, rootExpression, meta } = parser.parse(text);
    return {
      chars: [...text].length,
      hasRoot: Boolean(root ?? rootExpression),
      incomplete: meta.incomplete,
      unresolved: meta.unresolved,
      errors: meta.errors.map((error: { message: string }) => error.message),
    };
  });
  writeFileSync(new URL(name.replace(/\.oui$/, ".json"), here), JSON.stringify(goldens, null, 1) + "\n");
}

console.log(`Wrote ${names.length} goldens`);

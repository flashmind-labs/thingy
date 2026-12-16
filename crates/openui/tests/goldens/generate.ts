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

/// The tree as the renderer sees it: props evaluated against the declared
/// state, with a query reading as its defaults.
function evaluated(result: any) {
  if (!result.root && !result.rootExpression) return null;
  const state: Record<string, unknown> = { ...result.stateDeclarations };
  const ctx: any = { getState: (name: string) => state[name] ?? null, resolveRef: () => null };
  const queries = new Map<string, unknown>();
  for (const query of result.queryStatements) queries.set(query.statementId, query.defaultsAST ? core.evaluate(query.defaultsAST, ctx) : null);
  ctx.resolveRef = (name: string) => queries.get(name) ?? null;
  const errors: unknown[] = [];
  const root = core.evaluateRoot(result, { ctx, library: thingyLibrary, errors });
  return { root, errors };
}

/// Where a stream is cut: after each line, before each newline, inside the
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
  const parsed = parser.parse(source);
  const stream = core.createStreamingParser(schema, thingyLibrary.root);
  const steps = cuts(source).map(end => {
    const text = source.slice(0, end);
    return { text, complete: false, result: stream.set(text, false) };
  });
  steps.push({ text: source, complete: true, result: stream.set(source, true) });
  const golden = { source, parse: parsed, evaluated: evaluated(parsed), stream: steps };
  writeFileSync(new URL(name.replace(/\.oui$/, ".json"), here), JSON.stringify(golden) + "\n");
}

console.log(`Wrote ${names.length} goldens`);

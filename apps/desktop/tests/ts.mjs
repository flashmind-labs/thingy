// Lets `node --test` load the TypeScript sources: esbuild strips the types,
// so this works on a Node built without its own TypeScript support. An .svg
// file loads as its markup, as build.mjs bundles it. Uses `register` rather
// than `registerHooks` so Node 22's `require(esm)` linking (used by jsdom)
// stays intact.
// Run as `node --import ./tests/ts.mjs --test tests/*.test.ts`.
import { register } from "node:module";
import { readFileSync } from "node:fs";
import { transformSync } from "esbuild";

if (!import.meta.url.endsWith("?loader")) {
  register(new URL("./ts.mjs?loader", import.meta.url));
}

export async function load(url, context, next) {
  if (url.startsWith("file:") && url.endsWith(".svg")) return { format: "module", source: `export default ${JSON.stringify(readFileSync(new URL(url), "utf8"))};`, shortCircuit: true };
  if (!url.startsWith("file:") || (!url.endsWith(".ts") && !url.endsWith(".tsx"))) return next(url, context);
  const { code } = transformSync(readFileSync(new URL(url), "utf8"), { loader: url.endsWith(".tsx") ? "tsx" : "ts", jsx: "automatic", format: "esm", sourcefile: url });
  return { format: "module", source: code, shortCircuit: true };
}

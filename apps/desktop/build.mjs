// Bundles src/ into dist/, next to the HTML and CSS Tauri serves.
// `--watch` rebuilds on every change, for `cargo tauri dev`.
import * as esbuild from "esbuild";
import { cpSync, readdirSync, rmSync } from "node:fs";

import { fileURLToPath } from "node:url";

cpSync(new URL("../diagrams/assets/", import.meta.url), new URL("dist/diagrams/", import.meta.url), { recursive: true });
cpSync(new URL("node_modules/maplibre-gl/dist/maplibre-gl-csp-worker.js", import.meta.url), new URL("dist/maplibre-gl-csp-worker.js", import.meta.url));

// PDF.js reads its worker, fonts and decoders next to the app's pages.
const pdfjs = new URL("node_modules/pdfjs-dist/", import.meta.url), pdf = new URL("dist/pdf/", import.meta.url);
for (const folder of ["cmaps", "standard_fonts", "wasm", "iccs"]) cpSync(new URL(`${folder}/`, pdfjs), new URL(`${folder}/`, pdf), { recursive: true });
cpSync(new URL("legacy/build/pdf.worker.min.mjs", pdfjs), new URL("worker.js", pdf));
cpSync(new URL("LICENSE", pdfjs), new URL("LICENSE", pdf));

// Use MapLibre's CSP build so the worker loads from same-origin dist/maplibre-gl-csp-worker.js
// instead of an inline blob URL or v6's http(s)-only import.meta.url lookup (which fails on tauri://).
const maplibreCsp = {
  name: "maplibre-csp",
  setup(build) {
    const entry = fileURLToPath(new URL("node_modules/maplibre-gl/dist/maplibre-gl-csp.js", import.meta.url));
    build.onResolve({ filter: /^maplibre-gl$/ }, () => ({ path: entry }));
  },
};

// Chunks from earlier builds, named by their hash, would ship with the app.
const dist = new URL("dist/", import.meta.url);
for (const f of readdirSync(dist)) if (/-[A-Z0-9]{8}\.js$/.test(f)) rmSync(new URL(f, dist));

// The OpenUI runtime imports zod's namespace whole, which carries the error messages of every
// language. Nothing shows them, so they stay out of its chunk; English is loaded on its own.
const noZodLocales = {
  name: "no-zod-locales",
  setup(build) {
    build.onResolve({ filter: /^\.\.\/locales\/index\.js$/ }, args => args.importer.includes("/node_modules/zod/") ? { path: args.path, namespace: "empty" } : null);
    build.onLoad({ filter: /.*/, namespace: "empty" }, () => ({ contents: "export {}", loader: "js" }));
  },
};

const options = {
  absWorkingDir: import.meta.dirname,
  // One bundle per window, named for the HTML page that loads it.
  entryPoints: {
    app: "src/bar/app.ts",
    center: "src/center/center.ts",
    avatar: "src/avatar/avatar.ts",
    overlay: "src/overlay/overlay.ts",
    meeting: "src/meeting/meeting.ts",
    // The side panel reads spreadsheets in it.
    "sheet-worker": "src/chat/sheet-worker.ts",
    // The phone's microphone, on the audio thread.
    "mic-worklet": "src/chat/mic-worklet.ts",
  },
  outdir: "dist",
  bundle: true,
  format: "esm",
  target: "safari16",
  // Modules a window needs only on use load in their own chunks.
  splitting: true,
  plugins: [noZodLocales, maplibreCsp],
  // Logos imported from .svg files come in as their markup, drawn inline.
  loader: { ".svg": "text" },
  logLevel: "warning",
  // Minified outside watch mode: less to load and parse when a window opens. Functions keep
  // their names, for stack traces in logs.
  minify: !process.argv.includes("--watch"),
  keepNames: true,
  // React's development build validates and times every render; ship the production one.
  define: { "process.env.NODE_ENV": process.argv.includes("--watch") ? '"development"' : '"production"' },
};

// The script HTML dashboards load as thingy.js: one plain file, for a page outside the app.
const bridge = {
  ...options,
  entryPoints: { "dashboard-bridge": "src/lists/dashboard-bridge.ts" },
  format: "iife",
  splitting: false,
};

for (const each of [options, bridge]) {
  if (process.argv.includes("--watch")) await (await esbuild.context(each)).watch();
  else await esbuild.build(each);
}

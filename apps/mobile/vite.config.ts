import { defineConfig } from "vite";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
const mapDir = resolve("../desktop/node_modules/maplibre-gl/dist");
export default defineConfig({
  resolve: {
    dedupe: ["react", "react-dom", "jsqr"],
    alias: { "maplibre-gl": resolve(mapDir, "maplibre-gl-csp.js") },
  },
  plugins: [
    {
      name: "mobile-openui",
      enforce: "pre",
      resolveId(source, importer) {
        if (importer?.endsWith("/ui/maker-logos.ts") && source.endsWith(".svg"))
          return this.resolve(source + "?raw", importer, { skipSelf: true });
        if (importer?.endsWith("/ui/openui.tsx") && source === "./tauri.ts")
          return resolve("openui-bridge.ts");
        if (
          source === "../ui/tauri.ts" &&
          importer &&
          ["/settings/providers-view.tsx", "/settings/secrets-view.tsx", "/settings/model-badge.tsx"].some(
            (view) => importer.endsWith(view),
          )
        )
          return resolve("settings-bridge.ts");
      },
      generateBundle() {
        for (const name of [
          "index.html",
          "mermaid.min.js",
          "renderer.js",
          "scene3d.html",
          "scene3d.js",
          "scene3d.min.js",
          "MERMAID-LICENSE",
          "THREE-LICENSE",
          "THIRD-PARTY-LICENSES.txt",
        ]) {
          this.emitFile({
            type: "asset",
            fileName: "diagrams/" + name,
            source: readFileSync(resolve("../diagrams/assets", name)),
          });
        }
        const fileName = "maplibre-gl-csp-worker.js";
        this.emitFile({
          type: "asset",
          fileName,
          source: readFileSync(resolve(mapDir, fileName)),
        });
      },
    },
  ],
});

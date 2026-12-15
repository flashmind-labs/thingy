// live-panel/: the small window at the top of the screen that shows live mode while the bar is hidden. Entry: this
// file (dist/live-panel.js).
import "../ui/window-defaults.ts";
import "../ui/zoom.ts";
import { followSkin } from "../ui/skin.ts";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { LivePanel } from "./panel-view.tsx";

followSkin();
createRoot(document.body).render(createElement(LivePanel));

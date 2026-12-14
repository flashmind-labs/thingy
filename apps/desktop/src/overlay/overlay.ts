// overlay/: the two windows over the Mac's screen while the assistant uses it. Entry: this file
// (dist/overlay.js), loaded by both; `?part=` says which one a page is.
import "../ui/window-defaults.ts";
import { followSkin } from "../ui/skin.ts";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { Overlay } from "./overlay-view.tsx";
import { partOf } from "./overlay-state.ts";

followSkin();
const part = partOf(location.search);
document.body.dataset.part = part;
createRoot(document.body).render(createElement(Overlay, { part }));

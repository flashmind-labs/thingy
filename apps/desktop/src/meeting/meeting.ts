// meeting/: the small window over a call while Thingy takes notes. Entry: this file (dist/meeting.js).
import "../ui/window-defaults.ts";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { followSkin } from "../ui/skin.ts";
import { MeetingPanel } from "./meeting-view.tsx";

followSkin();
createRoot(document.body).render(createElement(MeetingPanel));

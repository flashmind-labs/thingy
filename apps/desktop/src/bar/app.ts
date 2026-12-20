import "../chat/copy-markdown.ts";

import "../chat/diagrams.ts";
// bar/: the bar's page, its views, keys, hints and live voice, and the pane
// the command center embeds it as. Entry: this file (dist/app.js).
// The bar: the popover the Option double tap opens.
import "../ui/window-defaults.ts";
import "../ui/zoom.ts";
import { mountServerConnection } from "../ui/server-connection.tsx";
import { followSkin } from "../ui/skin.ts";
import { guardClicks } from "../ui/clickguard.ts";

import { perfView } from "../ui/perf.ts";
followSkin();
guardClicks();
mountServerConnection();

perfView("bar");

import "./events.ts";
import { show } from "./views.ts";

show(null);

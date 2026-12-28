// The Highlights page: what the user marked in their chats, newest first.
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { openRecent } from "../chat/chat.ts";
import { highlights, loadHighlights, removeHighlight, showOnOpen, type ChatHighlight } from "../chat/highlights.ts";

let root: BarPageSlot | null = null;
const page = () => root ??= openBarPage(() => { root = null; });
let loaded = false;
let error = "";

export async function renderHighlights() {
  S.view = "highlights";
  error = "";
  draw();

  try {
    await loadHighlights();
  } catch (e) {
    error = String(e);
  }

  loaded = true;
  draw();
}

highlights.subscribe(draw);

function draw() {
  if (S.view !== "highlights") return;
  flushSync(() => page().show({ view: "highlights", props: {
    list: highlights.getState().list ?? [], loaded, error, hints: hintModel([["esc", "back"]]),
    open, remove: (highlight: ChatHighlight) => { void removeHighlight(highlight.id); },
  } }));
}

function open(highlight: ChatHighlight) {
  showOnOpen(highlight);
  void openRecent(highlight.session_id);
}

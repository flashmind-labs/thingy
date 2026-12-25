// Document behavior every window's entry imports first.

import { MOBILE } from "./platform.ts";

// Suppress the webview menu without stopping custom context menu handlers.
// On a phone the same event opens the toolbar with Copy over held text.
document.addEventListener("contextmenu", e => {
  if (!MOBILE || !selectable(e.target)) e.preventDefault();
}, true);

/// Whether text at `target` can be selected. WebKit knows only the prefixed name.
function selectable(target: EventTarget | null): boolean {
  return target instanceof Element && getComputedStyle(target).getPropertyValue("-webkit-user-select") !== "none";
}

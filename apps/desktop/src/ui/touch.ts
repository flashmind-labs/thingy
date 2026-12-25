// On a phone the app must not show that a browser draws it. A web view keeps
// hover styles on what was last tapped and rings what a script focused; here
// both follow a finger instead, for every rule in the page's stylesheets.
import { MOBILE } from "./platform.ts";

/// Rings show on a text field, and on anything while a keyboard moves the focus.
const RINGED = ":focus-visible:where(input, textarea, select, [contenteditable], :root[data-keys] *)";

/// `selector` as a phone reads it: nothing is hovered, and a tap rings nothing.
export const touchSelector = (selector: string) => selector
  .replace(/:hover(?![\w-])/g, ":not(*)")
  .replace(/:focus-visible(?![\w-]|:where\()/g, RINGED);

/// What shows its own buttons while it is the last thing tapped, as under a pointer on a computer.
const REVEALS = ".turn, .oui-block, .dcoderen.user";
const FOCUS_KEYS = new Set(["Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]);

export function initTouch() {
  if (!MOBILE) return;
  for (const sheet of document.styleSheets) rewrite(sheet);

  document.addEventListener("click", event => {
    for (const old of document.querySelectorAll("[data-touched]")) old.removeAttribute("data-touched");
    if (!event.isTrusted) return;
    for (const at of event.composedPath()) if (at instanceof HTMLElement && at.matches(REVEALS)) at.dataset.touched = "";
  }, true);

  const root = document.documentElement;
  document.addEventListener("keydown", event => { if (FOCUS_KEYS.has(event.key)) root.dataset.keys = ""; }, true);
  document.addEventListener("pointerdown", () => { delete root.dataset.keys; }, true);
}

function rewrite(group: CSSStyleSheet | CSSGroupingRule) {
  for (const rule of group.cssRules) {
    if (rule instanceof CSSStyleRule) {
      const selector = touchSelector(rule.selectorText);
      if (selector !== rule.selectorText) rule.selectorText = selector;
    }

    if (rule instanceof CSSGroupingRule) rewrite(rule);
    else if (rule instanceof CSSImportRule && rule.styleSheet) rewrite(rule.styleSheet);
  }
}

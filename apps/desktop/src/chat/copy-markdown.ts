import TurndownService from "turndown";
import { gfm } from "turndown-plugin-gfm";

const markdown = new TurndownService({ headingStyle: "atx", codeBlockStyle: "fenced" });
markdown.use(gfm);
markdown.escape = text => text;

/// Takes out of `copy` what the page put into a text: its buttons, and where a link goes. A
/// picture that was not loaded leaves its address as words, so no copy of it loads by itself.
function withoutControls(copy: ParentNode) {
  for (const picture of copy.querySelectorAll<HTMLElement>(".dheldpic")) picture.replaceWith(`[${picture.getAttribute("aria-label")?.replace("Load picture", "Picture") ?? "Picture"}]`);
  for (const control of copy.querySelectorAll("button, .dlinkto")) control.remove();
}

/// The markdown of a rendered quote, without its copy buttons. Turndown reads
/// a detached copy, so the page is left as it is.
export function quotedMarkdown(quote: Element): string {
  const container = document.createElement("div");
  container.append(...[...quote.childNodes].map(node => node.cloneNode(true)));
  withoutControls(container);
  return markdown.turndown(container);
}

/// The markdown of the selected part of a reply, without its copy buttons.
export function rangeMarkdown(range: Range): string {
  const fragment = range.cloneContents();
  withoutControls(fragment);

  const inside = range.commonAncestorContainer;
  const el = inside instanceof Element ? inside : inside.parentElement;
  if (el?.closest("pre, code")) return fragment.textContent ?? "";

  const container = document.createElement("div");
  container.append(fragment);
  return markdown.turndown(container);
}

/// The reply rendered as markdown that holds `node`, if any.
export function output(node: Node | null): Element | null {
  const el = node instanceof Element ? node : node?.parentElement;
  return el?.closest(".dcoderen.agent.md") ?? null;
}

document.addEventListener("copy", event => {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || !event.clipboardData) return;
  const start = output(selection.anchorNode), end = output(selection.focusNode);
  if (!start || start !== end) return;
  const text = rangeMarkdown(selection.getRangeAt(0));
  if (!text) return;
  event.clipboardData.setData("text/plain", text);
  event.preventDefault();
});

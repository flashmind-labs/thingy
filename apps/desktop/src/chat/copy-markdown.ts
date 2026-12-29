import TurndownService from "turndown";
import { gfm } from "turndown-plugin-gfm";

const markdown = new TurndownService({ headingStyle: "atx", codeBlockStyle: "fenced" });
markdown.use(gfm);
markdown.escape = text => text;

/// The markdown of a rendered quote, without its copy buttons. Turndown reads
/// a detached copy, so the page is left as it is.
export function quotedMarkdown(quote: Element): string {
  const container = document.createElement("div");
  container.append(...[...quote.childNodes].map(node => node.cloneNode(true)));
  container.querySelectorAll("button").forEach(button => button.remove());
  return markdown.turndown(container);
}

/// The markdown of the selected part of a reply, without its copy buttons.
export function rangeMarkdown(range: Range): string {
  const fragment = range.cloneContents();
  fragment.querySelectorAll("button").forEach(button => button.remove());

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

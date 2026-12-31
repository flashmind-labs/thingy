import TurndownService from "turndown";
import { gfm } from "turndown-plugin-gfm";

const markdown = new TurndownService({ headingStyle: "atx", codeBlockStyle: "fenced" });
markdown.use(gfm);
markdown.escape = text => text;
// A line break or a bare pipe in a cell would end it.
markdown.addRule("tableCell", {
  filter: ["th", "td"],
  replacement: (content, cell) => `${cell.previousElementSibling ? "" : "|"} ${content.trim().replace(/\s*\n\s*/g, " ").replace(/\|/g, "\\|")} |`,
});

/// Takes out of `copy` what the page put into a text: its buttons, and where a link goes. A
/// picture that was not loaded leaves its address as words, so no copy of it loads by itself.
function withoutControls(copy: ParentNode) {
  for (const picture of copy.querySelectorAll<HTMLElement>(".dheldpic")) picture.replaceWith(`[${picture.getAttribute("aria-label")?.replace("Load picture", "Picture") ?? "Picture"}]`);
  for (const control of copy.querySelectorAll("button, .dlinkto, .ditems, .dcode-host")) control.remove();
}

/// The markdown of what `element`, a whole reply or a quote, holds, without its copy buttons.
/// Turndown reads a detached copy, so the page is left as it is.
export function contentMarkdown(element: Element): string {
  const container = document.createElement("div");
  container.append(...[...element.childNodes].map(node => node.cloneNode(true)));
  withoutControls(container);
  return markdown.turndown(container);
}

const elementAt = (node: Node | null) => node instanceof Element ? node : node?.parentElement ?? null;

/// Makes `copy`, the selected rows of `source`, a whole table again: a Markdown table needs its
/// header, and a first row selected from its middle needs the cells before that to stay in line.
function completeTable(copy: HTMLTableElement, source: HTMLTableElement, range: Range) {
  if (!source.tHead) return;

  const start = elementAt(range.startContainer)?.closest<HTMLTableCellElement>("td, th");
  const first = copy.rows[0];
  if (first && start && source.contains(start) && !source.tHead.contains(start)) {
    for (let column = 0; column < start.cellIndex; column++) first.prepend(document.createElement("td"));
  }

  // A drag that stops at the edge of a row takes in the row with none of its text.
  for (const row of [...copy.rows]) if (!row.textContent.trim()) row.remove();

  copy.tHead?.remove();
  copy.prepend(source.tHead.cloneNode(true));
}

/// The markdown of the selected part of a reply, without its copy buttons.
export function rangeMarkdown(range: Range): string {
  const fragment = range.cloneContents();
  withoutControls(fragment);

  const el = elementAt(range.commonAncestorContainer);
  if (el?.closest("pre, code")) return fragment.textContent ?? "";

  const container = document.createElement("div");
  const around = el?.closest("td, th") ? null : el?.closest("table") ?? null;

  if (around) {
    // The selected cells, rows or sections come without the table they are in.
    const table = document.createElement("table");
    if (el instanceof HTMLTableRowElement) table.insertRow().append(fragment);
    else table.append(fragment);

    const cells = [...table.querySelectorAll("td, th")].filter(cell => cell.textContent.trim());
    if (cells.length === 1) return contentMarkdown(cells[0]);

    completeTable(table, around, range);
    container.append(table);
  } else {
    container.append(fragment);
    const source = elementAt(range.startContainer)?.closest("table"), table = container.querySelector("table");
    if (source && table && el?.contains(source)) completeTable(table, source, range);
  }

  return markdown.turndown(container);
}

/// The reply rendered as markdown that holds `node`, if any.
export function output(node: Node | null): Element | null {
  return elementAt(node)?.closest(".dcoderen.agent.md") ?? null;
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

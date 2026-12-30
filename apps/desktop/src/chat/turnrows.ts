// Markdown answers in a Thingy chat and a coding agent's session: copy
// controls for their code blocks and quotes.
import { contentMarkdown } from "./copy-markdown.ts";
import { copy, writeClipboard } from "../ui/parts.ts";
import { COPY_ICON, ICON } from "../ui/icons.tsx";

/// The content width, in pixels, from which a table may leave the reply's 680px of text. One a little
/// wider than the text wraps a cell or two instead, and stays in line with the text.
const WIDE_TABLE = 808;
/// About what a character and the room between two columns take in a reply's table.
const CHARACTER = 7.3, COLUMN_GAP = 28;

/// Whether `table` needs clearly more width than the reply's column with no cell wrapped. It counts
/// characters, since the answer is not on the page yet.
function isWide(table: HTMLTableElement): boolean {
  const longest: number[] = [];

  for (const row of table.rows) {
    for (const [column, cell] of [...row.cells].entries()) longest[column] = Math.max(longest[column] ?? 0, cell.textContent.trim().length);
  }

  return longest.reduce((width, length) => width + length * CHARACTER + COLUMN_GAP, 0) > WIDE_TABLE;
}

/// An answer with copy controls for code blocks and quotes, and its wide tables marked. It edits
/// the parsed HTML, since text in an attribute can look like a tag.
export function answerHtml(html: string): string {
  if (!/<(pre|blockquote|table|a)\b/.test(html)) return html;

  const answer = document.createElement("template");
  answer.innerHTML = html;
  markBareLinks(answer.content);

  for (const block of answer.content.querySelectorAll("pre")) {
    block.classList.add("dcode");
    block.insertAdjacentHTML("afterbegin", `<button class="dcopy" data-copy title="Copy">Copy</button>`);
  }
  for (const quote of answer.content.querySelectorAll("blockquote")) {
    quote.insertAdjacentHTML("afterend", `<button type="button" class="dcopy dquote-copy" data-copy aria-label="Copy quote" title="Copy quote">${COPY_ICON}</button>`);
  }

  for (const table of answer.content.querySelectorAll("table")) {
    if (isWide(table)) table.classList.add("wide");
  }

  return answer.innerHTML;
}

/// Marks each link whose words are its own web address, which shows cut short in a chip with the
/// whole address as its title. The text stays whole, so Copy and Find still see all of it.
function markBareLinks(root: ParentNode) {
  for (const link of root.querySelectorAll("a")) {
    const text = link.textContent.trim();
    if (!/^https?:\/\/\S+$/.test(text)) continue;
    link.classList.add("dlink-bare");
    link.title = text;
  }
}

/// A sent message's HTML with its bare links marked, as a reply's are.
export function promptLinks(html: string): string {
  if (!/<a\b/.test(html)) return html;

  const prompt = document.createElement("template");
  prompt.innerHTML = html;
  markBareLinks(prompt.content);
  return prompt.innerHTML;
}

/// Copies the code block or quote containing the button.
export function copyCode(btn: HTMLElement) {
  const parent = btn.classList.contains("dquote-copy") ? btn.previousElementSibling : btn.parentElement;
  if (!parent) return;

  const text = parent.tagName === "BLOCKQUOTE" ? contentMarkdown(parent) : parent.querySelector("code")?.textContent ?? "";
  const copying = btn.classList.contains("dquote-copy") ? writeClipboard(text).then(() => {
    btn.innerHTML = ICON.check;
    btn.setAttribute("aria-label", "Copied");
    btn.title = "Copied";
    setTimeout(() => {
      if (!btn.isConnected) return;

      btn.innerHTML = COPY_ICON;
      btn.setAttribute("aria-label", "Copy quote");
      btn.title = "Copy quote";
    }, 1200);
  }) : copy(text, btn);
  copying.catch(error => {
    console.warn(error);
    btn.textContent = "Copy failed";
  });
}

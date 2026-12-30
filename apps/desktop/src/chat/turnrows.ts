// Markdown answers in a Thingy chat and a coding agent's session: copy
// controls for their code blocks and quotes.
import { parse } from "tldts";
import type { Source } from "./sources-view.tsx";
import { sourceSite } from "../ui/format.ts";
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

/// Keep the full text of compact reply links for Copy and Find.
function markBareLinks(root: ParentNode) {
  for (const link of root.querySelectorAll("a")) {
    const text = link.textContent.trim();
    if (!/^https?:\/\/\S+$/.test(text)) continue;
    link.classList.add("dlink-bare");
    link.title = text;
  }
}

export function promptLinks(html: string, sources: readonly Source[]): string {
  if (!/<a\b/.test(html)) return html;

  const prompt = document.createElement("template");
  prompt.innerHTML = html;

  for (const link of prompt.content.querySelectorAll<HTMLAnchorElement>("a[href]")) {
    const text = link.textContent.trim();
    if (link.childElementCount || !/^https?:\/\//i.test(text) || !URL.canParse(text)) continue;

    const url = new URL(text);
    if (url.href !== link.href || url.username || url.password) continue;

    const title = sources.find(source => source.url === text || source.url === url.href)?.title.trim();
    const slug = url.pathname.split("/").filter(Boolean).at(-1);
    const site = sourceSite(url.href);
    const label = slug && /^[a-z0-9]+(?:-[a-z0-9]+)+$/i.test(slug) && slug.length <= 72
      ? slug.charAt(0).toUpperCase() + slug.slice(1).replaceAll("-", " ")
      : url.host;

    link.classList.add("dlink-mention");
    link.title = text;
    link.textContent = title && title !== text && title.length <= 100 ? title : label;
    const icon = document.createElement("span");
    icon.className = "dlink-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.dataset.initial = site.charAt(0).toUpperCase();

    if (url.protocol === "https:" && !url.port && parse(url.hostname).isIcann) {
      const image = document.createElement("img");
      image.alt = "";
      image.loading = "lazy";
      image.referrerPolicy = "no-referrer";
      image.src = new URL("/favicon.ico?size=16", url.origin).href;
      icon.append(image);
    }

    link.prepend(icon);
  }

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

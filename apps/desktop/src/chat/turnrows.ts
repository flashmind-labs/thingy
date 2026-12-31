// Markdown answers in a Thingy chat and a coding agent's session: copy
// controls for their code blocks and quotes.
import { parse } from "tldts";
import type { Source } from "./sources-view.tsx";
import { sourceSite } from "../ui/format.ts";
import { contentMarkdown } from "./copy-markdown.ts";
import { copy, writeClipboard } from "../ui/parts.ts";
import { COPY_ICON, ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";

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
  if (!/<(pre|blockquote|table)\b/.test(html)) return html;

  const answer = document.createElement("template");
  answer.innerHTML = html;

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

/// The most of a reply that a notification shows, in characters.
const PREVIEW_CHARACTERS = 160;

/// The start of `html` as one line of plain text, without its code blocks.
export function replyPreview(html: string): string {
  const reply = document.createElement("template");
  reply.innerHTML = html;
  for (const hidden of reply.content.querySelectorAll("pre, button")) hidden.remove();
  for (const block of reply.content.querySelectorAll("p, li, h1, h2, h3, h4, h5, h6, th, td, br")) block.after(" ");

  const characters = Array.from((reply.content.textContent ?? "").replace(/\s+/g, " ").trim());
  if (characters.length <= PREVIEW_CHARACTERS) return characters.join("");
  return `${characters.slice(0, PREVIEW_CHARACTERS).join("").trimEnd()}…`;
}

function linkLabel(url: URL): string {
  const pull = url.hostname === "github.com" && /^\/([^/]+)\/([^/]+)\/pull\/(\d+)(?:\/|$)/.exec(url.pathname);
  if (pull) return `${pull[1]}/${pull[2]}#${pull[3]}`;

  const slug = url.pathname.split("/").filter(Boolean).at(-1);
  return slug && /^[a-z0-9]+(?:-[a-z0-9]+)+$/i.test(slug) && slug.length <= 72
    ? slug.charAt(0).toUpperCase() + slug.slice(1).replaceAll("-", " ")
    : url.host;
}

export function messageLinks(html: string, sources: readonly Source[], author: "user" | "assistant"): string {
  if (!/<a\b/.test(html)) return html;

  const message = document.createElement("template");
  message.innerHTML = html;

  for (const link of message.content.querySelectorAll<HTMLAnchorElement>("a[href]")) {
    const text = link.textContent.trim();
    if (link.childElementCount || !/^https?:\/\//i.test(text) || !URL.canParse(text)) continue;

    const url = new URL(text);
    if (url.href !== link.href || url.username || url.password) continue;

    const title = sources.find(source => source.url === text || source.url === url.href)?.title.trim();
    link.classList.add("dlink-mention");
    link.title = text;
    link.textContent = title && title !== text && title.length <= 100 ? title : linkLabel(url);
    const icon = document.createElement("span");
    icon.className = "dlink-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.dataset.initial = sourceSite(url.href).charAt(0).toUpperCase();

    // A reply must not contact a site just because the assistant linked it.
    if (url.hostname === "github.com") {
      icon.classList.add("github");
    } else if (author === "user" && url.protocol === "https:" && !url.port && parse(url.hostname).isIcann) {
      const image = document.createElement("img");
      image.alt = "";
      image.loading = "lazy";
      image.referrerPolicy = "no-referrer";
      image.src = new URL("/favicon.ico?size=16", url.origin).href;
      icon.append(image);
    }

    link.prepend(icon);
  }

  return message.innerHTML;
}

/// The most sites whose declared icon is remembered.
const MAX_DECLARED_ICONS = 200;
/// What each linked site's page declares, so a site is asked about once.
const declaredIcons = new Map<string, Promise<string | null>>();

function declaredIcon(site: string): Promise<string | null> {
  const known = declaredIcons.get(site);
  if (known) return known;

  const oldest = declaredIcons.keys().next();
  if (declaredIcons.size >= MAX_DECLARED_ICONS && !oldest.done) declaredIcons.delete(oldest.value);

  const found = invoke<string | null>("find_site_icon", { site }).catch(error => {
    console.warn("no declared icon", { site, error });
    declaredIcons.delete(site);
    return null;
  });
  declaredIcons.set(site, found);
  return found;
}

/// Hides a link's icon that did not load, then shows the one the site's page declares, if any.
export async function replaceBrokenIcon(image: HTMLImageElement) {
  image.hidden = true;
  if (image.dataset.replaced) return;

  image.dataset.replaced = "true";
  const icon = await declaredIcon(new URL(image.src).origin);
  if (!icon) return;

  image.src = icon;
  image.hidden = false;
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

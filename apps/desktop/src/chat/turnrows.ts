// Markdown answers in a Thingy chat and a coding agent's session: copy
// controls for their code blocks and quotes.
import { parse } from "tldts";
import type { Source } from "./sources-view.tsx";
import { sourceSite } from "../ui/format.ts";
import { contentMarkdown } from "./copy-markdown.ts";
import { copy, writeClipboard } from "../ui/parts.ts";
import { COPY_ICON, ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { ICON_SHOWN } from "../ui/patch-html.ts";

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
    const icon = document.createElement("link-icon");
    icon.className = "dlink-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.dataset.initial = sourceSite(url.href).charAt(0).toUpperCase();

    const { domain, isIcann } = parse(url.hostname);
    if (url.hostname === "github.com") {
      icon.classList.add("github");
    } else if (url.protocol === "https:" && !url.port && domain && isIcann) {
      // A reply's link is asked about by its domain only: a subdomain it made up could carry text out.
      icon.dataset.site = author === "user" ? url.origin : `https://${domain}`;
    }

    link.prepend(icon);
  }

  return message.innerHTML;
}

/// The most sites whose icon is remembered.
const MAX_SITE_ICONS = 200;
/// The copy of each linked site's icon that the server gave, so a site is asked about once.
const siteIcons = new Map<string, Promise<string | null>>();

function siteIcon(site: string): Promise<string | null> {
  const known = siteIcons.get(site);
  if (known) return known;

  const oldest = siteIcons.keys().next();
  if (siteIcons.size >= MAX_SITE_ICONS && !oldest.done) siteIcons.delete(oldest.value);

  const found = invoke<string | null>("find_site_icon", { site })
    // Only a copy: an older server answers a URL, which would have the app ask the site.
    .then(icon => icon?.startsWith("data:image/") ? icon : null)
    .catch(error => {
      console.warn("no site icon", { site, error });
      siteIcons.delete(site);
      return null;
    });
  siteIcons.set(site, found);
  return found;
}

/// A link's icon. The picture is drawn in a shadow root, so the text around it stays as it was
/// written and `patchHtml` keeps it.
class LinkIcon extends HTMLElement {
  connectedCallback() {
    const site = this.dataset.site;
    if (site && !this.shadowRoot) void this.draw(this.attachShadow({ mode: "open" }), site);
  }

  private async draw(shadow: ShadowRoot, site: string) {
    const icon = await siteIcon(site);
    if (!icon) return;

    const image = document.createElement("img");
    image.alt = "";
    image.width = image.height = 16;
    image.style.gridArea = "1 / 1";
    image.addEventListener("load", () => this.toggleAttribute(ICON_SHOWN, true));
    image.addEventListener("error", () => image.remove());
    image.src = icon;
    shadow.append(image);
  }
}

customElements.define("link-icon", LinkIcon);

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

// Text of another person as the page draws it. It arrives as sanitized HTML
// (chat/markdown.rs, web/markdown.ts), which still loads pictures, draws live
// cards and carries classes of this app. Here it keeps its words and their
// shape, and nothing that acts, hides or loads by itself.
import { answerHtml } from "../chat/turnrows.ts";
import { esc } from "../ui/format.ts";
import { invoke } from "../ui/tauri.ts";
import { heldPicture, shownAddress, webUrl } from "./held-picture.ts";
import { inView, settle, settling } from "./steady.ts";

/// Whose words a text of a chat is: the user's or their assistant's, the same where it can
/// repeat a person who shared a chat, as in that chat or in a turn that read it, or that person's.
export type TextOrigin = "own" | "beside_shared" | "shared";

/// `html`, sanitized, as a text of `origin` is drawn.
export function drawnHtml(html: string, origin: TextOrigin): string {
  switch (origin) {
    case "own": return html;
    case "beside_shared": return allowed(html, OWN);
    case "shared": return answerHtml(allowed(html, THEIRS));
  }
}

/// Whether the pictures of a text of `origin` wait for a press, in its cards too.
export const holdsPictures = (origin: TextOrigin) => origin !== "own";

// ---------- What stays ----------

/// Elements that only shape text.
const TEXT = ["p", "br", "hr", "div", "h1", "h2", "h3", "h4", "h5", "h6", "strong", "b", "em", "i", "del", "s", "u", "sub", "sup", "small", "mark", "kbd", "code", "pre", "blockquote", "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "dl", "dt", "dd"];
/// Formulas.
const MATH = ["math", "mi", "mn", "mo", "ms", "mtext", "mspace", "mrow", "mfrac", "msqrt", "mroot", "msub", "msup", "msubsup", "munder", "mover", "munderover", "mmultiscripts", "mprescripts", "none", "mtable", "mtr", "mtd", "mpadded", "mphantom", "mstyle", "merror", "semantics", "annotation"];
const MATH_ATTRIBUTES = ["display", "displaystyle", "fence", "form", "largeop", "linethickness", "mathvariant", "movablelimits", "scriptlevel", "separator", "stretchy", "symmetric"];
/// The shapes of the app's own icons, as in a product card's copy button.
const ICON = ["svg", "g", "path", "rect", "circle", "line", "polyline"];
const ICON_ATTRIBUTES = ["width", "height", "viewBox", "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "d", "x", "y", "rx", "ry", "cx", "cy", "r", "x1", "x2", "y1", "y2", "points"];
/// Elements whose contents are not text to read.
const DROPPED = new Set(["script", "style", "template", "noscript", "svg", "object", "iframe", "head", "title", "select", "canvas"]);

/// What of a text stays, by allowlist: an element not named leaves its text, and an attribute
/// not named goes. So nothing the app does not know can fetch.
interface Rules {
  elements: ReadonlySet<string>;
  attributes: ReadonlySet<string>;
  /// Whether links to a mail address stay.
  mail: boolean;
}

/// Another person's text: its words, their shape, its links and a place for each picture.
const THEIRS: Rules = { elements: new Set([...TEXT, ...MATH]), attributes: new Set(["start", ...MATH_ATTRIBUTES]), mail: false };
/// The user's or their assistant's, beside it: also what draws the assistant's cards.
const OWN: Rules = {
  elements: new Set([...TEXT, ...MATH, ...ICON, "span", "button", "details", "summary"]),
  attributes: new Set(["start", "class", "title", "type", "align", "colspan", "rowspan", "aria-label", "aria-hidden", "data-copy", "style", ...MATH_ATTRIBUTES, ...ICON_ATTRIBUTES]),
  mail: true,
};

/// Whether attribute `name` may hold `value`: no style or color reads an address.
function harmless(name: string, value: string): boolean {
  switch (name) {
    case "style": return value.split(";").every(part => !part.trim() || /^\s*(color|border-color|margin-left|height)\s*:[\w\s#.%-]*$/.test(part));
    case "fill":
    case "stroke": return /^[\w#-]*$/.test(value);
    case "start": return /^\d{1,9}$/.test(value);
    default: return true;
  }
}

/// `html`, read where nothing loads or runs, with only what `rules` allow.
function allowed(html: string, rules: Rules): string {
  const template = document.createElement("template");
  template.innerHTML = html;
  template.content.replaceChildren(...[...template.content.childNodes].flatMap(node => kept(node, rules)));
  return template.innerHTML;
}

function kept(node: Node, rules: Rules): Node[] {
  if (node.nodeType === Node.TEXT_NODE) return [node.cloneNode()];
  if (!(node instanceof Element)) return [];
  const name = node.localName, stays = rules.elements.has(name);
  if (DROPPED.has(name) && !stays) return [];
  if (name === "img") return pictureOf(node);
  // The mark of a task in a list, which the web's Markdown draws as a box.
  if (name === "input") return node.getAttribute("type") === "checkbox" ? [document.createTextNode(node.hasAttribute("checked") ? "\u2611" : "\u2610")] : [];
  if (name === "video" || name === "audio") return linked(node.getAttribute("src") ?? node.querySelector("source")?.getAttribute("src") ?? null, [document.createTextNode(name === "video" ? "Video" : "Audio")], THEIRS);

  const inside = [...node.childNodes].flatMap(child => kept(child, rules));
  if (name === "a") return linked(node.getAttribute("href"), inside, rules, node);
  // Any other element leaves its text, so nothing it held is hidden.
  if (!stays) return inside;

  const copy = document.createElementNS(node.namespaceURI, name);
  keepAttributes(node, copy, rules);
  copy.append(...inside);
  return [copy];
}

function keepAttributes(from: Element, to: Element, rules: Rules) {
  for (const { name, value } of from.attributes) if (rules.attributes.has(name) && harmless(name, value)) to.setAttribute(name, value);
}

// ---------- Links and pictures ----------

/// The link to `href` around `inside`, in place of `was`. Where it goes stands after it, unless
/// its text says it. In a link that is a whole card it stands with the card's words.
function linked(href: string | null, inside: Node[], rules: Rules, was: Element | null = null): Node[] {
  const mail = rules.mail && href !== null && /^mailto:/i.test(href);
  const url = mail ? new URL(href) : webUrl(href);
  if (!url) return inside;

  const link = document.createElement("a");
  if (was) keepAttributes(was, link, rules);
  link.href = url.href;
  link.append(...inside);
  link.title = url.href;
  const said = (link.textContent ?? "").trim(), { text, whole } = shownAddress(url);
  // A user name or a host in other letters can make the text look like another address.
  if (!url.username && !url.password && (said === url.href || (whole && said === text))) return [link];

  const place = document.createElement("small");
  place.className = "dlinkto";
  place.textContent = text;
  const words = link.querySelector(".dprod-info, .drec-info");
  if (words) { words.append(place); return [link]; }
  return [link, document.createTextNode(" "), place];
}

/// The place of `picture`: a button that names its address and loads it. Its description when it
/// has no web address. A product card has no room for either, and shows a place of its own.
function pictureOf(picture: Element): Node[] {
  if (picture.closest(".dprod-img, .drec")) return [];
  const alt = picture.getAttribute("alt") ?? "", src = picture.getAttribute("src") ?? "", held = heldPicture(src, alt);
  if (!held) return alt.trim() ? [document.createTextNode(alt)] : [];

  const button = document.createElement("button");
  button.type = "button";
  button.className = "dheldpic";
  button.dataset.picture = new URL(src, document.baseURI).href;
  button.dataset.alt = held.alt;
  if (held.rest !== null) button.dataset.rest = held.rest;
  button.title = "Load picture";
  button.setAttribute("aria-label", held.label);
  button.innerHTML = `<b>${esc(held.address)}</b><small>${esc(held.alt)}</small>`;
  return [button];
}

/// Loads the held picture a click on `target` asks for, or first shows its whole address. Whether there was one.
export function loadHeldPicture(target: EventTarget | null): boolean {
  const place = target instanceof Element ? target.closest<HTMLButtonElement>(".dheldpic") : null;
  if (!place) return false;
  if (settling(place) || !inView(place)) return true;

  // A long address shows whole first, as its end can hold what the chat read.
  if (place.dataset.rest !== undefined) {
    const address = place.querySelector("b");
    if (address) address.textContent = place.dataset.rest;
    delete place.dataset.rest;
    settle(place);
    return true;
  }

  const picture = document.createElement("img");
  picture.referrerPolicy = "no-referrer";
  picture.alt = place.dataset.alt ?? "";
  picture.addEventListener("error", () => {
    const failed = document.createElement("span");
    failed.className = "dmuted";
    failed.textContent = "This picture did not load.";
    picture.replaceWith(failed);
  }, { once: true });
  picture.src = place.dataset.picture ?? "";
  place.replaceWith(picture);
  return true;
}

/// A click in another person's text outside a chat's own page, as in a preview: a held picture
/// loads, and a link opens in the browser.
export function clickOtherText(event: { target: EventTarget | null; preventDefault(): void }) {
  const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>("a[href]") : null;
  if (loadHeldPicture(event.target)) return event.preventDefault();
  if (!link) return;
  event.preventDefault();
  void invoke("open_url", { url: link.href }).catch(() => {});
}

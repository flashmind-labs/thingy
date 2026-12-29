// Text of another person as the page draws it. It arrives as sanitized HTML
// (chat/markdown.rs, web/markdown.ts), which still loads pictures, draws live
// cards and carries classes of this app. Here it keeps its words and their
// shape, and nothing that acts, hides or loads by itself.
import { answerHtml } from "../chat/turnrows.ts";
import { esc } from "../ui/format.ts";
import { invoke } from "../ui/tauri.ts";

/// Whose words a text of a chat is: the user's or their assistant's, the same
/// in a chat that someone shared, where it can repeat them, or that person's.
export type TextOrigin = "own" | "beside_shared" | "shared";

/// `html`, sanitized, as a text of `origin` is drawn.
export function drawnHtml(html: string, origin: TextOrigin): string {
  switch (origin) {
    case "own": return html;
    case "beside_shared": return edited(html, content => { for (const picture of content.querySelectorAll("img")) holdPicture(picture); });
    case "shared": return answerHtml(otherHtml(html));
  }
}

/// `html` read where nothing loads or runs, changed, and written out again.
function edited(html: string, change: (content: DocumentFragment) => void): string {
  const template = document.createElement("template");
  template.innerHTML = html;
  change(template.content);
  return template.innerHTML;
}

// ---------- What stays ----------

/// Elements that only shape text, kept without their attributes.
const TEXT = new Set(["p", "br", "hr", "div", "h1", "h2", "h3", "h4", "h5", "h6", "strong", "b", "em", "i", "del", "s", "u", "sub", "sup", "small", "mark", "kbd", "code", "pre", "blockquote", "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "dl", "dt", "dd"]);
/// Formulas, kept with the attributes that lay them out.
const MATH = new Set(["math", "mi", "mn", "mo", "ms", "mtext", "mspace", "mrow", "mfrac", "msqrt", "mroot", "msub", "msup", "msubsup", "munder", "mover", "munderover", "mmultiscripts", "mprescripts", "none", "mtable", "mtr", "mtd", "mpadded", "mphantom", "mstyle", "merror", "semantics", "annotation"]);
const MATH_ATTRIBUTES = ["display", "displaystyle", "fence", "form", "largeop", "linethickness", "mathvariant", "movablelimits", "scriptlevel", "separator", "stretchy", "symmetric"];
const MATH_NAMESPACE = "http://www.w3.org/1998/Math/MathML";
/// Elements whose contents are not text to read.
const DROPPED = new Set(["script", "style", "template", "noscript", "svg", "object", "iframe", "head", "title", "select", "audio", "video", "canvas"]);

/// Another person's `html` with only its text, its shape, its links and a
/// place for each picture. Everything not known to be harmless goes.
function otherHtml(html: string): string {
  return edited(html, content => content.replaceChildren(...[...content.childNodes].flatMap(kept)));
}

function kept(node: Node): Node[] {
  if (node.nodeType === Node.TEXT_NODE) return [node.cloneNode()];
  if (!(node instanceof Element)) return [];
  const name = node.localName;
  if (DROPPED.has(name)) return [];

  if (name === "img") {
    const place = pictureOf(node);
    return place ? [place] : [];
  }

  const inside = [...node.childNodes].flatMap(kept);
  if (name === "a") return linked(node.getAttribute("href"), inside);
  const math = node.namespaceURI === MATH_NAMESPACE && MATH.has(name);
  // Any other element leaves its text, so nothing it held is hidden.
  if (!math && !TEXT.has(name)) return inside;

  const copy = math ? document.createElementNS(MATH_NAMESPACE, name) : document.createElement(name);
  if (math) for (const attribute of MATH_ATTRIBUTES) { const value = node.getAttribute(attribute); if (value !== null) copy.setAttribute(attribute, value); }
  if (name === "ol" && /^\d{1,9}$/.test(node.getAttribute("start") ?? "")) copy.setAttribute("start", node.getAttribute("start") ?? "");
  copy.append(...inside);
  return [copy];
}

// ---------- Links and pictures ----------

/// The most of an address that shows; the host comes first, so it always does.
const SHOWN_ADDRESS = 60;

/// `address` when it is a web page's, else `null`.
function webUrl(address: string | null): URL | null {
  try {
    const url = new URL(address ?? "");
    return url.protocol === "https:" || url.protocol === "http:" ? url : null;
  } catch {
    return null;
  }
}

/// Where `url` goes, to read: its host, then its path. A user name before the host, which can
/// look like another host, stays out.
function shownAddress(url: URL): string {
  const text = `${url.host}${url.pathname === "/" ? "" : url.pathname}${url.search}`;
  return text.length > SHOWN_ADDRESS ? `${text.slice(0, SHOWN_ADDRESS)}…` : text;
}

/// The link to `href` around `inside`, with where it goes after it unless its text says so.
function linked(href: string | null, inside: Node[]): Node[] {
  const url = webUrl(href);
  if (!url) return inside;

  const link = document.createElement("a");
  link.href = url.href;
  link.title = url.href;
  link.append(...inside);
  const said = (link.textContent ?? "").trim();
  if (said === href || said === url.href) return [link];

  const place = document.createElement("small");
  place.className = "dlinkto";
  place.textContent = shownAddress(url);
  return [link, " ", place].map(part => typeof part === "string" ? document.createTextNode(part) : part);
}

/// The place of `picture`: a button that names its address and loads it. `null` when it has no web address.
function pictureOf(picture: Element): HTMLButtonElement | null {
  const url = webUrl(picture.getAttribute("src"));
  if (!url) return null;

  const button = document.createElement("button"), alt = picture.getAttribute("alt")?.trim() || "Picture", address = shownAddress(url);
  button.type = "button";
  button.className = "dheldpic";
  button.dataset.picture = url.href;
  button.dataset.alt = alt;
  button.title = "Load picture";
  button.setAttribute("aria-label", `Load picture: ${alt}, ${address}`);
  button.innerHTML = `<b>${esc(alt)}</b><small>${esc(address)}</small>`;
  return button;
}

/// Puts the place of `picture` where it is. One with no web address loads nothing and stays; a
/// product card has no room for a place and shows its own.
function holdPicture(picture: HTMLImageElement) {
  if (picture.closest(".dprod-img, .drec")) return picture.remove();
  const place = pictureOf(picture);
  if (place) picture.replaceWith(place);
}

/// Loads the held picture a click on `target` asks for. Whether there was one.
export function loadHeldPicture(target: EventTarget | null): boolean {
  const place = target instanceof Element ? target.closest<HTMLButtonElement>(".dheldpic") : null;
  if (!place) return false;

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

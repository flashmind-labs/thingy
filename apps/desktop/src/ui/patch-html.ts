// A streaming reply is written again on each update. Blocks that did not change
// stay in the page, so what is drawn beside them does not load again, and a
// block of text that grew keeps its elements.
interface Block { source: string; node: ChildNode }
const written = new WeakMap<HTMLElement, Block[]>();

/// What a block shows whole, and what is made again when it changes: media
/// and code something else draws over.
const WHOLE = "img, picture, video, audio, iframe, svg, pre";

const isElement = (node: Node): node is Element => node.nodeType === 1;
const whole = (node: Node) => isElement(node) && (node.matches(WHOLE) || node.querySelector(WHOLE) !== null);

const words = new Intl.Segmenter(undefined, { granularity: "word" });

/// Cuts `node` after `left` characters, at the end of the word they reach
/// into, and gives how many are left over.
function cut(node: Node, left: number): number {
  if (node.nodeType === 3) {
    const text = node.nodeValue ?? "";
    if (text.length <= left) return left - text.length;

    const word = words.segment(text).containing(left - 1);
    node.nodeValue = text.slice(0, word ? word.index + word.segment.length : left);
    return 0;
  }

  for (const child of [...node.childNodes]) {
    if (left <= 0) child.remove();
    else left = cut(child, left);
  }
  return left;
}

/// Makes `live` hold what `next` does, keeping the elements both have.
function grow(live: Node, next: Node) {
  if (live.nodeType !== 1) { if (live.nodeValue !== next.nodeValue) live.nodeValue = next.nodeValue; return; }

  const wanted = [...next.childNodes];
  wanted.forEach((child, index) => {
    const at = live.childNodes[index];
    if (!at) live.appendChild(child);
    else if (alike(at, child)) grow(at, child);
    else live.replaceChild(child, at);
  });
  while (live.childNodes.length > wanted.length) live.lastChild?.remove();
}

/// Marks a block of a reply that is on another of its pages. The page sets it
/// on what shows; the markup never has it.
export const OFF_PAGE = "data-off-page";
/// Marks an `<h3>` heading that names one item in an inline item dropdown.
export const ITEM_HEAD = "data-item-head";
/// Marks a link's icon that shows its picture, also set by the page only.
export const ICON_SHOWN = "data-shown";

/// A node without what it holds or its page mark.
function shell(node: Node): Node {
  const copy = node.cloneNode(false);
  if (isElement(copy)) {
    copy.removeAttribute(OFF_PAGE);
    copy.removeAttribute(ITEM_HEAD);
    copy.removeAttribute(ICON_SHOWN);
  }
  return copy;
}

/// Whether two nodes differ only in what they hold.
const alike = (a: Node, b: Node) => a.nodeType === b.nodeType && (a.nodeType !== 1 || shell(a).isEqualNode(shell(b)));

/// How many characters `node`, a block, types out: none when it shows whole.
const typedLength = (node: Node) => whole(node) ? 0 : node.textContent?.length ?? 0;

function parse(document: Document, html: string) {
  const template = document.createElement("template");
  template.innerHTML = html;
  return template;
}

/// How many characters `html` types out.
export const textLength = (html: string) => [...parse(document, html).content.childNodes].reduce((sum, node) => sum + typedLength(node), 0);

/// Shows `html` in `el`: all of it, or its first `limit` characters of text.
/// Media and code show whole once the text before them does.
export function patchHtml(el: HTMLElement, html: string, limit = Infinity) {
  const template = parse(el.ownerDocument, html);

  let before = 0;
  for (const node of [...template.content.childNodes]) {
    const left = limit - before, length = typedLength(node);
    before += length;
    if (left < 0 || (left === 0 && length > 0)) node.remove();
    else if (length > left) cut(node, left);
  }

  const next = [...template.content.childNodes].map((node): Block => ({ source: "outerHTML" in node ? String(node.outerHTML) : node.textContent ?? "", node }));
  const last = written.get(el) ?? [];

  let kept = 0;
  while (kept < next.length && last[kept]?.source === next[kept]!.source && last[kept]!.node.parentNode === el) kept++;

  // The block being written grows in place, so its marks and motion go on.
  const old = last[kept], grown = next[kept];
  if (old && grown && old.node.parentNode === el && !whole(old.node) && !whole(grown.node) && alike(old.node, grown.node)) {
    grow(old.node, grown.node);
    next[kept] = { source: grown.source, node: old.node };
    last[kept] = next[kept]!;
    kept++;
  }

  // What follows the last kept block goes, with anything drawn there.
  const end = kept ? last[kept - 1]!.node : null;
  while (el.lastChild && el.lastChild !== end) el.lastChild.remove();

  el.append(...next.slice(kept).map(block => block.node));
  written.set(el, [...last.slice(0, kept), ...next.slice(kept)]);
}

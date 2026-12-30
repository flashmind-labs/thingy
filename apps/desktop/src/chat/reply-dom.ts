import type { ChatBody } from "../ui/turn.ts";
import { reducedMotion } from "../ui/dom.ts";
import { releaseClick } from "../ui/followend.ts";
import { ITEM_HEAD, OFF_PAGE } from "../ui/patch-html.ts";
import { updateChatNavigation } from "./navigation-view.tsx";
import { clampItemPick, parseItemTitle, type ItemPick, type ReplyItemTitle } from "./reply-items-state.ts";

// The sections and item groups of a reply, read from the headings in the page,
// so they follow a reply while it is written.

/// The fewest sections a reply has a list and pages for.
const FEWEST = 4;
/// The fewest `###` headings a reply turns into an inline item dropdown.
const FEWEST_ITEMS = 2;
/// Room, in pixels, left above what is scrolled to.
export const LEAD = 12;
/// Asks a reply for the section or item after or before the one it is at.
export const STEP = "reply-step";
/// Asks an itemized reply to switch to a specific item index.
export const SHOW_ITEM = "reply-show-item";

export const bodyOf = (element: Element | null) => element?.closest<ChatBody>(".dbody") ?? null;

/// The headings that start the sections of `text`: `<h1>` or `<h2>` when it has at least four.
export function headings(text: HTMLElement): Element[] {
  const blocks = [...text.children];
  return ["H1", "H2"].map(level => blocks.filter(block => block.tagName === level)).find(found => found.length >= FEWEST) ?? [];
}

export const titlesOf = (text: HTMLElement) => headings(text).map(heading => heading.textContent?.trim() ?? "");

/// The `<h3>` headings that form an inline item dropdown: two or more, when the reply has no `<h1>` or `<h2>`.
export function itemHeadings(text: HTMLElement): Element[] {
  const blocks = [...text.children];
  if (blocks.some(block => block.tagName === "H1" || block.tagName === "H2")) return [];

  const found = blocks.filter(block => block.tagName === "H3");
  return found.length >= FEWEST_ITEMS ? found : [];
}

export const itemTitlesOf = (text: HTMLElement): ReplyItemTitle[] =>
  itemHeadings(text).map(heading => parseItemTitle(heading.textContent ?? ""));

/// The section each block of `text` is in. What comes before the first heading is in the first.
export function sectionOf(text: HTMLElement, block: Element): number {
  return Math.max(0, headings(text).findLastIndex(heading => heading === block || !!(heading.compareDocumentPosition(block) & Node.DOCUMENT_POSITION_FOLLOWING)));
}

/// Which item `0..k-1` direct child `block` belongs to, or null for intro, `.ditems`, or trailing prose after `---`.
export function itemOf(text: HTMLElement, block: Element): number | null {
  const starts = itemHeadings(text);
  if (!starts.length || block.classList.contains("ditems")) return null;

  const startSet = new Set(starts), lastStart = starts[starts.length - 1];
  let item = -1, pastLast = false;

  for (const child of text.children) {
    if (child.classList.contains("ditems")) continue;

    if (startSet.has(child)) {
      item++;
      pastLast = child === lastStart;
    } else if (pastLast && child.tagName === "HR") {
      item = -1;
      pastLast = false;
    }

    if (child === block) return item >= 0 ? item : null;
  }

  return null;
}

/// Marks the blocks of `text` that are not on `page`; none are when it is null.
export function showPage(text: HTMLElement, page: number | null) {
  if (itemHeadings(text).length > 0) return;

  const starts = new Set(headings(text));
  let section = -1;

  for (const block of text.children) {
    if (starts.has(block)) section++;
    block.toggleAttribute(OFF_PAGE, page !== null && starts.size > 0 && Math.max(0, section) !== page);
  }
}

/// Marks the blocks of an itemized reply for `pick`, leaving intro blocks and trailing prose after `---` visible.
export function showItem(text: HTMLElement, pick: ItemPick) {
  const starts = itemHeadings(text);

  if (!starts.length) {
    text.removeAttribute("data-items");
    const clearOffPage = headings(text).length === 0;
    for (const block of text.children) {
      block.removeAttribute(ITEM_HEAD);
      if (clearOffPage) block.removeAttribute(OFF_PAGE);
    }
    return;
  }

  const chosen = clampItemPick(pick, starts.length);
  text.setAttribute("data-items", chosen.kind);

  const startSet = new Set(starts), lastStart = starts[starts.length - 1];
  let item = -1, pastLast = false;

  for (const block of text.children) {
    if (block.classList.contains("ditems")) continue;

    const isStart = startSet.has(block);
    if (isStart) {
      item++;
      pastLast = block === lastStart;
    } else if (pastLast && block.tagName === "HR") {
      item = -1;
      pastLast = false;
    }

    block.toggleAttribute(ITEM_HEAD, isStart);

    if (item < 0) {
      block.removeAttribute(OFF_PAGE);
      continue;
    }

    const interItemRule = !isStart && !pastLast && block.tagName === "HR";
    const hidden = chosen.kind === "one" && (item !== chosen.index || interItemRule);
    block.toggleAttribute(OFF_PAGE, hidden);
  }
}

/// Reveals the dropdown item containing `node`, when `node` sits inside one.
export function revealItemOf(node: Node) {
  const element = node instanceof Element ? node : node.parentElement;
  const text = element?.closest<HTMLElement>(".dreplytext");
  if (!text) return;

  const block = [...text.children].find(child => child.contains(node));
  const index = block ? itemOf(text, block) : null;
  if (index !== null) text.dispatchEvent(new CustomEvent<number>(SHOW_ITEM, { detail: index }));
}

/// Scrolls the chat so `element` is at its top. The chat stops following its
/// end, and lets go of the button that was clicked.
export function scrollToTop(element: Element, smooth: boolean) {
  const body = bodyOf(element);
  if (!body) return;

  releaseClick(body);
  body.stuck = false;
  const top = body.scrollTop + element.getBoundingClientRect().top - body.getBoundingClientRect().top - barHeight(element) - LEAD;
  body.scrollTo({ top, behavior: smooth && !reducedMotion() ? "smooth" : "instant" });
  updateChatNavigation(body);
}

/// The room the list takes at the top of a narrow chat, above the text it heads.
function barHeight(element: Element) {
  const text = element.closest(".dreplytext"), list = text?.parentElement?.querySelector(".dsections");
  return text && list && list.getBoundingClientRect().right <= text.getBoundingClientRect().right + 1 ? list.getBoundingClientRect().height : 0;
}

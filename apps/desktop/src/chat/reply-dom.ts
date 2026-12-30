import type { ChatBody } from "../ui/turn.ts";
import { reducedMotion } from "../ui/dom.ts";
import { releaseClick } from "../ui/followend.ts";
import { OFF_PAGE } from "../ui/patch-html.ts";
import { updateChatNavigation } from "./navigation-view.tsx";

// The sections of a long reply, read from the headings in the page, so they
// follow a reply while it is written.

/// The fewest sections a reply has a list and pages for.
const FEWEST = 4;
/// Room, in pixels, left above what is scrolled to.
export const LEAD = 12;

export const bodyOf = (element: Element | null) => element?.closest<ChatBody>(".dbody") ?? null;

/// The headings that start the sections of `text`: those of the first level it has enough of.
export function headings(text: HTMLElement): Element[] {
  const blocks = [...text.children];
  return ["H1", "H2", "H3"].map(level => blocks.filter(block => block.tagName === level)).find(found => found.length >= FEWEST) ?? [];
}

export const titlesOf = (text: HTMLElement) => headings(text).map(heading => heading.textContent?.trim() ?? "");

/// The section each block of `text` is in. What comes before the first heading is in the first.
export function sectionOf(text: HTMLElement, block: Element): number {
  return Math.max(0, headings(text).findLastIndex(heading => heading === block || !!(heading.compareDocumentPosition(block) & Node.DOCUMENT_POSITION_FOLLOWING)));
}

/// Marks the blocks of `text` that are not on `page`; none are when it is null.
export function showPage(text: HTMLElement, page: number | null) {
  const starts = new Set(headings(text));
  let section = -1;

  for (const block of text.children) {
    if (starts.has(block)) section++;
    block.toggleAttribute(OFF_PAGE, page !== null && starts.size > 0 && Math.max(0, section) !== page);
  }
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

import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { flushSync } from "react-dom";
import { PANE } from "../bar/core.ts";
import type { Reading } from "../ui/appearance-state.ts";
import { reducedMotion } from "../ui/dom.ts";
import { dropRoom, keepRoom, releaseClick } from "../ui/followend.ts";
import { Icon } from "../ui/icons.tsx";
import { OFF_PAGE } from "../ui/patch-html.ts";
import { reading, setReading, subscribeAppearance } from "../ui/skin.ts";
import type { ChatBody } from "../ui/turn.ts";
import { chatAsk } from "./chat-shell.tsx";
import { atBottom } from "./logscroll.ts";
import { updateChatNavigation } from "./navigation-view.tsx";

// The sections of a long reply: a list of them that marks the one being read,
// and pages that show one at a time. They are read from the headings in the
// page, so they follow a reply while it is written.

/// The fewest sections a reply has a list and pages for.
const FEWEST = 4;
/// Room, in pixels, left above a section or a page scrolled to.
const LEAD = 12;
/// How far below the top of the chat, in pixels, a heading counts as reached.
const REACHED = 120;

/// On a chat's body, shows every page of its replies at once, for find to read.
export const ALL_PAGES = "data-all-pages";
/// Asks the reply a block is in to turn to its page.
const TURN_TO = "reply-turn-to";
/// Asks a reply for the section after or before the one it is at.
const STEP = "reply-step";

export interface ReplySections {
  titles: readonly string[];
  /// The section being read, which is the page that shows.
  at: number;
  reading: Reading;
  /// Goes to a section: its page, or its place in the scroll.
  go(to: number): void;
  read(reading: Reading): void;
}

/// The headings that start the sections of `text`: those of the first level it has enough of.
function headings(text: HTMLElement): Element[] {
  const blocks = [...text.children];
  return ["H1", "H2", "H3"].map(level => blocks.filter(block => block.tagName === level)).find(found => found.length >= FEWEST) ?? [];
}

/// The section each block of `text` is in. What comes before the first heading is in the first.
function sectionOf(text: HTMLElement, block: Element): number {
  return Math.max(0, headings(text).findLastIndex(heading => heading === block || !!(heading.compareDocumentPosition(block) & Node.DOCUMENT_POSITION_FOLLOWING)));
}

/// Marks the blocks of `text` that are not on `page`; none are when it is null.
function showPage(text: HTMLElement, page: number | null) {
  const starts = new Set(headings(text));
  let section = -1;

  for (const block of text.children) {
    if (starts.has(block)) section++;
    block.toggleAttribute(OFF_PAGE, page !== null && starts.size > 0 && Math.max(0, section) !== page);
  }
}

const bodyOf = (element: Element | null) => element?.closest<ChatBody>(".dbody") ?? null;

/// Scrolls the chat so `element` is at its top. The chat stops following its
/// end, and lets go of the button that was clicked.
function scrollToTop(element: Element, smooth: boolean) {
  const body = bodyOf(element);
  if (!body) return;

  releaseClick(body);
  body.stuck = false;
  const top = body.scrollTop + belowTop(element, body);
  dropRoom(body);
  body.scrollTo({ top, behavior: smooth && !reducedMotion() ? "smooth" : "instant" });
  updateChatNavigation(body);
}

/// How far, in pixels, `element` is below where `scrollToTop` puts it.
function belowTop(element: Element, body: ChatBody) {
  return element.getBoundingClientRect().top - body.getBoundingClientRect().top - barHeight(element) - LEAD;
}

/// Runs `turn`, which changes the page of the reply `text`, and keeps the reply's top where it
/// is on screen. A top scrolled out of view comes back to the top of the chat.
function turnInPlace(text: HTMLElement, turn: () => void) {
  const body = bodyOf(text), reply = text.parentElement;
  if (!body || !reply) return turn();

  // Read first: the browser scrolls up when the next page is shorter.
  const below = Math.max(0, belowTop(text, body));
  turn();

  releaseClick(body);
  body.stuck = false;
  const top = body.scrollTop + belowTop(text, body) - below;
  dropRoom(body);
  keepRoom(body, reply, top);
  body.scrollTo({ top, behavior: "instant" });
  updateChatNavigation(body);
}

/// The room the list takes at the top of a narrow chat, above the text it heads.
function barHeight(element: Element) {
  const text = element.closest(".dreplytext"), list = text?.parentElement?.querySelector(".dsections");
  return text && list && list.getBoundingClientRect().right <= text.getBoundingClientRect().right + 1 ? list.getBoundingClientRect().height : 0;
}

/// The section of `text` the reader is in, or null while the reply is out of view.
function sectionInView(text: HTMLElement): number | null {
  const body = bodyOf(text);
  if (!body) return null;

  const view = body.getBoundingClientRect(), own = text.getBoundingClientRect();
  if (own.bottom < view.top || own.top > view.bottom) return null;
  // The last sections may never reach the top.
  const line = atBottom(body) ? view.bottom : view.top + REACHED;
  return Math.max(0, headings(text).findLastIndex(heading => heading.getBoundingClientRect().top <= line));
}

/// The sections of the reply in `box`, null for one without enough of them.
export function useReplySections(box: RefObject<HTMLDivElement | null>): ReplySections | null {
  const mode = useSyncExternalStore(subscribeAppearance, reading);
  const [titles, setTitles] = useState<readonly string[]>([]);
  const [at, setAt] = useState(0);
  const page = useRef<number | null>(null);
  const picked = useRef(false);
  const sectioned = titles.length > 0;
  page.current = mode === "pages" ? at : null;

  // Blocks that come in for another page are marked before they are painted.
  useLayoutEffect(() => {
    const text = box.current;
    if (!text || !PANE) return;

    const update = () => {
      showPage(text, page.current);
      const next = headings(text).map(heading => heading.textContent?.trim() ?? "");
      setTitles(now => now.length === next.length && now.every((title, index) => title === next[index]) ? now : next);
    };
    const changes = new MutationObserver(update);
    changes.observe(text, { childList: true, characterData: true, subtree: true });
    update();
    return () => changes.disconnect();
  }, []);

  useLayoutEffect(() => { if (box.current && PANE) showPage(box.current, page.current); }, [mode, at]);

  // Only the reply the pages were picked in stays at its section; the others start at their first.
  useLayoutEffect(() => {
    if (mode === "pages" && !picked.current) setAt(0);
    picked.current = false;
  }, [mode]);

  useEffect(() => {
    const text = box.current, body = bodyOf(text);
    if (!text || !body || !sectioned || mode !== "scroll") return;

    let frame = 0;
    const follow = () => { frame ||= requestAnimationFrame(() => { frame = 0; setAt(now => sectionInView(text) ?? now); }); };
    body.addEventListener("scroll", follow, { passive: true });
    follow();
    return () => { body.removeEventListener("scroll", follow); cancelAnimationFrame(frame); };
  }, [mode, sectioned, titles]);

  const go = (to: number) => {
    const text = box.current;
    if (!text || to < 0 || to >= titles.length) return;

    if (mode === "pages") {
      turnInPlace(text, () => flushSync(() => setAt(to)));
    } else {
      const heading = headings(text)[to];
      if (heading) scrollToTop(heading, true);
    }
  };

  useEffect(() => {
    const text = box.current;
    if (!text || !sectioned || mode !== "pages") return;

    const turnTo = (event: Event) => { if (event.target instanceof Element) { const block = event.target; flushSync(() => setAt(sectionOf(text, block))); } };
    const key = (event: KeyboardEvent) => {
      const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
      if (!step || event.defaultPrevented || event.shiftKey || event.metaKey || event.altKey || event.ctrlKey) return;
      if (!turnsPages(event.target, text) || !inMiddle(text)) return;
      event.preventDefault();
      go(at + step);
    };
    text.addEventListener(TURN_TO, turnTo);
    document.addEventListener("keydown", key);
    return () => { text.removeEventListener(TURN_TO, turnTo); document.removeEventListener("keydown", key); };
  }, [mode, sectioned, at, titles]);

  useEffect(() => {
    const text = box.current;
    if (!text || !sectioned) return;

    const step = (event: Event) => {
      if (!(event instanceof CustomEvent) || typeof event.detail !== "number") return;
      const to = at + event.detail;
      if (to < 0 || to >= titles.length) return;
      event.preventDefault();
      go(to);
    };
    text.addEventListener(STEP, step);
    return () => text.removeEventListener(STEP, step);
  }, [mode, sectioned, at, titles]);

  if (!sectioned) return null;

  const read = (next: Reading) => {
    const text = box.current;
    if (!text || next === mode) return;

    picked.current = true;
    flushSync(() => setReading(next));
    const heading = headings(text)[at];
    scrollToTop(next === "scroll" && at > 0 && heading ? heading : text, false);
  };

  return { titles, at: Math.min(at, titles.length - 1), reading: mode, go, read };
}

/// Turns the last reply in sight of `body` that has sections one on or back, as "next page" said
/// in Talk asks; false when none has one there.
export function stepReply(body: ChatBody, step: 1 | -1): boolean {
  const view = body.getBoundingClientRect();
  const text = [...body.querySelectorAll<HTMLElement>(".dreplytext")].reverse().find(reply => {
    const own = reply.getBoundingClientRect();
    return headings(reply).length > 0 && own.bottom > view.top && own.top < view.bottom;
  });
  return !!text && !text.dispatchEvent(new CustomEvent<number>(STEP, { detail: step, cancelable: true }));
}

/// Whether an arrow pressed on `target` may turn a page: with nothing typed in the prompt, or in the reply.
function turnsPages(target: EventTarget | null, text: HTMLElement) {
  if (target === chatAsk.current) return !chatAsk.current?.value;
  return target === document.body || (target instanceof Node && !!text.parentElement?.contains(target));
}

/// Whether `text`'s reply is across the middle of the chat, as only one can be.
function inMiddle(text: HTMLElement) {
  const view = bodyOf(text)?.getBoundingClientRect(), own = text.parentElement?.getBoundingClientRect();
  if (!view?.height || !own) return false;
  const middle = view.top + view.height / 2;
  return own.top <= middle && own.bottom > middle;
}

/// Turns the reply that holds `node` to its page, when that is not the one that shows.
export function turnToPageOf(node: Node) {
  const block = node.parentElement?.closest(`.dreplytext > [${OFF_PAGE}]`);
  block?.dispatchEvent(new Event(TURN_TO, { bubbles: true }));
}

const place = ({ at, titles }: ReplySections, running: boolean) => `${at + 1} of ${titles.length}${running ? " so far" : ""}`;

/// The sections beside the reply, or in a narrow chat one line above it that opens them.
export function SectionList({ parts, running }: { parts: ReplySections; running: boolean }) {
  const box = useRef<HTMLElement>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent) => { if (event.target instanceof Node && !box.current?.contains(event.target)) setOpen(false); };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  return <nav className={`dsections${open ? " open" : ""}`} aria-label="Sections of this reply" ref={box}>
    <div className="dsections-top">
      <span className="dsections-name">In this reply</span>
      <button type="button" className="dsections-now" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="chev" /><span>{place(parts, running)}</span><b>{parts.titles[parts.at]}</b></button>
      <div className="dreading" role="group" aria-label="How long replies read">
        <button type="button" aria-label="Scroll" title="Scroll" aria-pressed={parts.reading === "scroll"} onClick={() => parts.read("scroll")}><Icon name="scroll" /></button>
        <button type="button" aria-label="Pages" title="Pages" aria-pressed={parts.reading === "pages"} onClick={() => parts.read("pages")}><Icon name="pages" /></button>
      </div>
    </div>
    <div className="dsections-list">{parts.titles.map((title, index) => <button type="button" key={index} aria-current={index === parts.at ? "true" : undefined} onClick={() => { setOpen(false); parts.go(index); }}>{title}</button>)}</div>
  </nav>;
}

/// The way to the pages before and after the one that shows.
export function ReplyPager({ parts, running }: { parts: ReplySections; running: boolean }) {
  const { at, titles, go } = parts, last = at === titles.length - 1;

  return <div className="dreplypager" role="group" aria-label="Pages of this reply">
    <button type="button" className="prev" disabled={at === 0} aria-label={at ? `Previous: ${titles[at - 1]}` : "Previous"} onClick={() => go(at - 1)}><Icon name="chev" /><span>{titles[at - 1] ?? "Previous"}</span></button>
    <span aria-live="polite">{place(parts, running)}</span>
    <button type="button" className="next" disabled={last} aria-label={last ? "Next" : `Next: ${titles[at + 1]}`} onClick={() => go(at + 1)}><span>{titles[at + 1] ?? (running ? "Writing…" : "End")}</span><Icon name="chev" /></button>
  </div>;
}

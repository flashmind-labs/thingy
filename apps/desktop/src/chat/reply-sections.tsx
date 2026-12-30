import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useStore } from "zustand";
import { PANE } from "../bar/core.ts";
import { Icon } from "../ui/icons.tsx";
import type { ChatBody } from "../ui/turn.ts";
import { chatAsk } from "./chat-shell.tsx";
import { atBottom } from "./logscroll.ts";
import { leaveReadMode, openReply, pageOf, readMode, replyChanged, turnPage } from "./read-mode.ts";
import { bodyOf, headings, scrollToTop, showPage, titlesOf } from "./reply-dom.ts";

// The sections of a long reply: a list of them that marks the one being read.

/// How far below the top of the chat, in pixels, a heading counts as reached.
const REACHED = 120;

/// Asks a reply for the section after or before the one it is at.
const STEP = "reply-step";

export interface ReplySections {
  titles: readonly string[];
  /// The section being read.
  at: number;
  /// Whether Read mode shows the reply, with that section as its page.
  reading: boolean;
  /// Goes to a section: its page, or its place in the scroll.
  go(to: number): void;
  /// Opens the reply in Read mode, at the section being read.
  read(): void;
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
export function useReplySections(box: RefObject<HTMLDivElement | null>, running: boolean): ReplySections | null {
  const [titles, setTitles] = useState<readonly string[]>([]);
  const [near, setNear] = useState(0);
  // Read again whenever Read mode changes.
  const page = useStore(readMode, () => pageOf(box.current)), reading = page !== null;
  const sectioned = titles.length > 0, at = Math.min(page ?? near, Math.max(0, titles.length - 1));

  // Blocks that come in for another page are marked before they are painted.
  useLayoutEffect(() => {
    const text = box.current;
    if (!text || !PANE) return;

    const update = () => {
      const next = titlesOf(text);
      showPage(text, pageOf(text));
      setTitles(now => now.length === next.length && now.every((title, index) => title === next[index]) ? now : next);
    };
    const changes = new MutationObserver(update);
    changes.observe(text, { childList: true, characterData: true, subtree: true });
    update();
    return () => { changes.disconnect(); if (pageOf(text) !== null) leaveReadMode(); };
  }, []);

  useLayoutEffect(() => { if (box.current) replyChanged(box.current, titles, running); }, [titles, running]);

  useEffect(() => {
    const text = box.current, body = bodyOf(text);
    if (!text || !body || !sectioned || reading) return;

    let frame = 0;
    const follow = () => { frame ||= requestAnimationFrame(() => { frame = 0; setNear(now => sectionInView(text) ?? now); }); };
    body.addEventListener("scroll", follow, { passive: true });
    follow();
    return () => { body.removeEventListener("scroll", follow); cancelAnimationFrame(frame); };
  }, [reading, sectioned, titles]);

  const go = (to: number) => {
    if (reading) return turnPage(to);
    const heading = box.current ? headings(box.current)[to] : undefined;
    if (heading) scrollToTop(heading, true);
  };

  useEffect(() => {
    const text = box.current;
    if (!text || !reading) return;

    const key = (event: KeyboardEvent) => {
      const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
      if (!step || event.defaultPrevented || event.shiftKey || event.metaKey || event.altKey || event.ctrlKey || !turnsPages(event.target, text)) return;
      event.preventDefault();
      turnPage(at + step);
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [reading, at]);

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
  }, [reading, sectioned, at, titles]);

  if (!sectioned) return null;
  return { titles, at, reading, go, read: () => { if (box.current) openReply(box.current, at); } };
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

/// Whether an arrow pressed on `target` may turn a page: with nothing typed in the prompt, or in Read mode's own parts.
function turnsPages(target: EventTarget | null, text: HTMLElement) {
  if (target === chatAsk.current) return !chatAsk.current?.value;
  return target === document.body || (target instanceof Element && (!!text.parentElement?.contains(target) || target.closest(".dread") !== null));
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
      {!parts.reading && <button type="button" className="dread-open" aria-label="Read mode" title="Read mode: this reply on its own, a page at a time" onClick={parts.read}><Icon name="pages" /></button>}
    </div>
    <div className="dsections-list">{parts.titles.map((title, index) => <button type="button" key={index} aria-current={index === parts.at ? "true" : undefined} onClick={() => { setOpen(false); parts.go(index); }}>{title}</button>)}</div>
  </nav>;
}

import { useEffect, useRef, useState, Fragment, type ReactNode } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { IC } from "../ui/icons.tsx";
import { WINDOWS, commandKey } from "../ui/platform.ts";
import type { GroupSlot } from "./state.ts";
import { IDLE, TICK_ANIMATION_MS, onWheel, scrollEdges, wheelKind, type ScrollEdges, type TickScroll } from "./sidebar-scroll-state.ts";

export interface SideLink { label: string; svg: string; current: boolean; shortcut: string; className: string; open(): void }
export interface SideFooter { text: string; dot: "off" | "bad" | "on"; action: "signin" | null }
export function SidebarItem({ label, svg, current, shortcut, open }: { label: string; svg: string; current: boolean; shortcut?: string; open(): void }) {
  return <button type="button" className="cc-si" aria-label={label} aria-current={current ? "true" : undefined} onClick={open}><span className="sidebar-icon" style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: svg }} /><span className="tt">{label}</span>{shortcut && <kbd>{shortcut}</kbd>}</button>;
}
export function SidebarGroup({ name, group }: { name: string; group: GroupSlot<unknown> }) {
  const items = group.items ?? [], [count, setCount] = useState(40), [height, setHeight] = useState(0), end = useRef<HTMLDivElement>(null), first = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = end.current;
    if (!el || typeof IntersectionObserver === "undefined") { if (typeof IntersectionObserver === "undefined") setCount(items.length); return; }
    let root: Element | null = el.parentElement;
    while (root && !/(auto|scroll)/.test(getComputedStyle(root).overflowY)) root = root.parentElement;
    const observer = new IntersectionObserver(entries => {
      const firstRow = first.current?.firstElementChild;
      if (!height && firstRow) { const measured = (el.getBoundingClientRect().top - firstRow.getBoundingClientRect().top) / Math.min(count, items.length); if (measured > 0) setHeight(measured); }
      if (entries.some(entry => entry.isIntersecting)) setCount(n => Math.min(items.length, n + 40));
    }, { root, rootMargin: "800px 0px" });
    observer.observe(el);
    return () => observer.disconnect();
  }, [count, height, items.length]);
  const none = group.empty?.() ?? "";
  const action = group.action;
  if (!items.length && !none) return null;
  const rows = <>
    <div ref={first} style={{ display: "contents" }}>{items.slice(0, count).map(item => <Fragment key={group.key(item)}>{group.render(item)}</Fragment>)}</div>
    {count < items.length && <div ref={end} style={{ height: height ? `${(items.length - count) * height}px` : undefined }} />}
  </>;

  return <div className={`cc-grp ${name}${name === "views" ? " cc-nav" : ""}`}>
    <h3>{group.onTitle ? <button type="button" className="cc-gt" onClick={group.onTitle}>{group.title}</button> : group.title}{action && <button type="button" aria-label={action.label} onClick={event => { event.stopPropagation(); action.run(); }} dangerouslySetInnerHTML={{ __html: IC.plus }} />}</h3>
    {!items.length && none && <span className="cc-si none">{none}</span>}
    {name === "chats" ? <ChatScroll>{rows}</ChatScroll> : rows}
  </div>;
}
const VISIBLE_CHATS = 10;

function ChatScroll({ children }: { children: ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState<ScrollEdges>({ awayFromTop: false, moreBelow: false });
  const scrollTo = useTickScroll(list);

  useEffect(() => {
    const el = list.current;
    if (!el) return;

    const updateEdges = () => {
      const next = scrollEdges({
        scrollTop: el.scrollTop,
        clientHeight: el.clientHeight,
        scrollHeight: el.scrollHeight,
      });
      setEdges(prev =>
        prev.awayFromTop === next.awayFromTop && prev.moreBelow === next.moreBelow ? prev : next,
      );
    };

    const limitRow = el.querySelector(`.cc-chat:nth-child(${VISIBLE_CHATS})`);
    const resize = () => {
      if (limitRow) {
        const height = limitRow.getBoundingClientRect().bottom - el.getBoundingClientRect().top + el.scrollTop;
        if (height > 0) el.style.maxHeight = `${height}px`;
      } else {
        el.style.maxHeight = "";
      }
      updateEdges();
    };

    resize();
    el.addEventListener("scroll", updateEdges, { passive: true });
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    if (limitRow) observer.observe(limitRow);
    return () => {
      el.removeEventListener("scroll", updateEdges);
      observer.disconnect();
    };
  }, [children]);

  const toTop = () => {
    scrollTo(0);
  };

  return (
    <div
      className="cc-chat-scroll-wrap"
      data-top={edges.awayFromTop ? "away" : "at"}
      data-bottom={edges.moreBelow ? "more" : "end"}
    >
      {edges.awayFromTop && (
        <button
          type="button"
          className="cc-scroll-top"
          aria-label="Scroll to latest chats"
          onClick={toTop}
        >
          <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M2.5 7.5L6 4l3.5 3.5" />
          </svg>
          <span>Newer chats above</span>
        </button>
      )}
      <div className="cc-chat-scroll" ref={list}>{children}</div>
    </div>
  );
}

const TOGGLE_KEYS = WINDOWS ? "Ctrl+\\" : "⌘\\";

export function SidebarShell({ host, links, groups, footer, signIn }: { host: HTMLElement; links: SideLink[]; groups: ReactNode; footer: SideFooter; signIn(): void }) {
  const [collapsed, setCollapsed] = useState(() => host.closest(".cwin")?.classList.contains("side-collapsed") ?? false);
  const toggle = () => {
    const win = host.closest<HTMLElement>(".cwin");
    if (!win) return;
    // Only a toggle plays the sidebar's fade, never the first draw.
    win.dataset.sideMoved = "";
    setCollapsed(win.classList.toggle("side-collapsed"));
  };
  const label = collapsed ? "Expand sidebar" : "Collapse sidebar";
  const list = useRef<HTMLDivElement>(null);
  useTickScroll(list);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !commandKey(e) || e.shiftKey || e.altKey || e.key !== "\\") return;
      e.preventDefault();
      toggle();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  });

  return <><div className="cc-head" data-tauri-drag-region="" /><div className="cc-brand"><span className="cc-mark"><AvatarFace mood="idle" /><b>Thingy</b></span><button type="button" className="cc-side-toggle" aria-label={label} aria-keyshortcuts={WINDOWS ? "Control+\\" : "Meta+\\"} data-tip-always="" data-keys={TOGGLE_KEYS} aria-expanded={!collapsed} aria-controls="side-content" onClick={toggle}><span><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2" /><path d="M9 4v16" /></svg></span></button></div><div ref={list} className="cc-side-list" id="side-content"><div className="cc-grp cc-nav">{links.map(link => <button key={link.label} type="button" className={`cc-si${link.className ? ` ${link.className}` : ""}`} aria-label={link.label} aria-current={link.current ? "true" : undefined} onClick={link.open}><span className="sidebar-icon" style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: link.svg }} /><span className="tt">{link.label}</span>{link.shortcut && <kbd>{link.shortcut}</kbd>}</button>)}</div>{groups}<div className="cc-foot"><span><span className={`ddot${footer.dot === "on" ? "" : ` ${footer.dot}`}`} /> {footer.text}</span>{footer.action === "signin" && <button type="button" className="quiet small" onClick={signIn}>Sign in</button>}</div></div><RailTip host={host} /></>;
}

const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

/// Animates `el.scrollTop` to `target` with a short ease-out curve.
/// Temporarily clears scroll-snap so WebKit does not fight intermediate frames.
function createScrollAnimator(el: HTMLElement) {
  let frame: number | null = null;
  let startTop = 0;
  let endTop = 0;
  let startTime: number | null = null;
  let duration = TICK_ANIMATION_MS;

  const stop = () => {
    if (frame === null) return;
    cancelAnimationFrame(frame);
    frame = null;
    startTime = null;
    el.style.scrollSnapType = "";
  };

  const step = (now: number) => {
    if (startTime === null) startTime = now - 16;
    const elapsed = Math.max(0, now - startTime);
    const t = duration > 0 ? Math.min(1, elapsed / duration) : 1;
    const eased = 1 - (1 - t) ** 3;
    el.scrollTop = startTop + (endTop - startTop) * eased;

    if (t < 1) {
      frame = requestAnimationFrame(step);
    } else {
      frame = null;
      startTime = null;
      el.scrollTop = endTop;
      el.style.scrollSnapType = "";
    }
  };

  const scrollTo = (top: number, ms = TICK_ANIMATION_MS) => {
    if (reduceMotion.matches) {
      stop();
      el.scrollTop = top;
      return;
    }

    if (frame !== null) cancelAnimationFrame(frame);
    startTop = el.scrollTop;
    endTop = top;
    if (Math.abs(endTop - startTop) < 0.5) {
      el.scrollTop = endTop;
      stop();
      return;
    }

    duration = ms;
    startTime = null;
    el.style.scrollSnapType = "none";
    frame = requestAnimationFrame(step);
  };

  return { scrollTo, stop };
}

/// Moves the list cleanly by rows per mouse wheel tick, accelerating when spun quickly.
/// A trackpad scrolls freely without DOM measurement and CSS scroll snap settles it on a row.
function useTickScroll(list: { current: HTMLElement | null }) {
  const scrollRef = useRef<(top: number) => void>(() => {});

  useEffect(() => {
    const el = list.current;
    if (!el) return;
    let state: TickScroll = IDLE;
    const animator = createScrollAnimator(el);
    scrollRef.current = (top: number) => {
      state = IDLE;
      animator.scrollTo(top);
    };

    const wheel = (e: WheelEvent) => {
      const maxTop = el.scrollHeight - el.clientHeight;
      // The collapsed rail does not scroll.
      if (maxTop <= 0) return;

      const chats = el.classList.contains("cc-chat-scroll");
      if (chats) e.stopPropagation();

      const ev = { deltaY: e.deltaY, deltaX: e.deltaX, deltaMode: e.deltaMode, ctrlKey: e.ctrlKey, at: e.timeStamp };
      const kind = wheelKind(state, ev);
      if (kind === "free") {
        animator.stop();
        state = { last: { kind, at: ev.at }, target: null };
        return;
      }

      if (getComputedStyle(el).overflowY === "visible") return;

      const top = el.getBoundingClientRect().top - el.scrollTop;
      const rows = [...el.querySelectorAll(chats ? ".cc-si" : ".cc-si:not(.chats .cc-si)")].map(row => row.getBoundingClientRect().top - top);
      const out = onWheel(state, ev, { scrollTop: el.scrollTop, maxTop, rows });
      state = out.state;
      if (out.scrollTo === null) return;

      e.preventDefault();
      animator.scrollTo(out.scrollTo);
    };

    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      scrollRef.current = () => {};
      animator.stop();
      el.removeEventListener("wheel", wheel);
    };
  }, [list]);

  return (top: number) => scrollRef.current(top);
}

interface Tip { text: string; keys: string; top: number; left: number }

/// The label and shortcut of the sidebar button under the pointer or keyboard focus, beside it.
/// Fixed, so the sidebar's scrolling list does not clip it. Labels show in the open sidebar, so
/// only the collapse button gets one there.
function RailTip({ host }: { host: HTMLElement }) {
  const [tip, setTip] = useState<Tip | null>(null);

  useEffect(() => {
    const show = (target: EventTarget | null) => {
      const button = target instanceof Element ? target.closest<HTMLElement>("button[aria-label]") : null;
      const rail = host.closest(".cwin")?.classList.contains("side-collapsed") ?? false;
      if (!button || !host.contains(button) || (!rail && !button.hasAttribute("data-tip-always"))) { setTip(null); return; }

      const box = button.getBoundingClientRect();
      setTip({ text: button.getAttribute("aria-label") ?? "", keys: button.dataset.keys ?? button.querySelector("kbd")?.textContent ?? "", top: box.top + box.height / 2, left: box.right + 8 });
    };
    const over = (e: Event) => show(e.target), focus = (e: FocusEvent) => { if (e.target instanceof Element && e.target.matches(":focus-visible")) show(e.target); };
    const hide = () => setTip(null);
    host.addEventListener("pointerover", over);
    host.addEventListener("pointerleave", hide);
    host.addEventListener("focusin", focus);
    host.addEventListener("focusout", hide);
    host.addEventListener("click", hide);
    return () => {
      host.removeEventListener("pointerover", over);
      host.removeEventListener("pointerleave", hide);
      host.removeEventListener("focusin", focus);
      host.removeEventListener("focusout", hide);
      host.removeEventListener("click", hide);
    };
  }, [host]);

  if (!tip) return null;
  return <div className="cc-tip" role="tooltip" style={{ top: tip.top, left: tip.left }}>{tip.text}{tip.keys && <kbd>{tip.keys}</kbd>}</div>;
}

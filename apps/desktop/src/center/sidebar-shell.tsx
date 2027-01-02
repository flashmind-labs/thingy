import { useEffect, useRef, useState, Fragment, type ReactNode } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { IC, Icon } from "../ui/icons.tsx";
import { MOBILE, WINDOWS, commandKey } from "../ui/platform.ts";
import type { GroupSlot } from "./state.ts";
import { scrollEdges, type ScrollEdges } from "./sidebar-scroll-state.ts";
import { useTickScroll } from "../ui/tick-scroll.ts";
import { BotsGrip } from "./bots-height.tsx";
import { SyncSidebarRow } from "./sync-status.tsx";

export interface SideLink { label: string; svg: string; current: boolean; shortcut: string; className: string; open(): void }
export interface SideFooter { text: string; dot: "off" | "bad" | "on"; action: "signin" | null }
export function SidebarItem({ label, svg, current, shortcut, open }: { label: string; svg: string; current: boolean; shortcut?: string; open(): void }) {
  return <button type="button" className="cc-si" aria-label={label} aria-current={current ? "true" : undefined} onClick={open}><span className="sidebar-icon" style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: svg }} /><span className="tt">{label}</span>{shortcut && <kbd>{shortcut}</kbd>}</button>;
}
export function SidebarGroup({ name, group }: { name: string; group: GroupSlot<unknown> }) {
  const items = group.items ?? [], [count, setCount] = useState(40), [height, setHeight] = useState(0), end = useRef<HTMLDivElement>(null), first = useRef<HTMLDivElement>(null);
  const head = group.head();
  // Slides only after a switch, never on the first draw.
  const switched = useRef(false);
  if (head.back) switched.current = true;
  const slide = switched.current ? (head.back ? "cc-slide-in" : "cc-slide-back") : "";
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
  }, [count, height, items.length, head.back]);
  const none = group.empty?.() ?? "";
  if (!items.length && !none && !head.actions.length) return null;
  const heading = (item: unknown, index: number) => {
    const section = group.section(item);
    if (section === null || (index > 0 && group.section(items[index - 1]) === section)) return null;
    return <div className="cc-day">{section}</div>;
  };
  const rows = <>
    <div ref={first} style={{ display: "contents" }}>{items.slice(0, count).map((item, index) => <Fragment key={group.key(item)}>{heading(item, index)}{group.render(item)}</Fragment>)}</div>
    {count < items.length && <div ref={end} style={{ height: height ? `${(items.length - count) * height}px` : undefined }} />}
  </>;

  return <div className={`cc-grp ${name}${name === "views" ? " cc-nav" : ""}`}>
    {name === "bots" && !MOBILE && <BotsGrip />}
    <h3>
      {head.onTitle ? <button type="button" className="cc-gt" onClick={head.onTitle}>{head.back && "‹ "}{head.title}</button> : head.title}
      {head.actions.length > 0 && <span className="cc-acts">{head.actions.map(action => <button key={action.label} type="button" aria-label={action.label} title={action.label} aria-pressed={action.icon === "archive" ? action.pressed : undefined} onClick={event => { event.stopPropagation(); action.run(); }}>{action.icon === "new" ? <span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: IC.plus }} /> : <Icon name={action.icon} size={13} />}</button>)}</span>}
    </h3>
    {name === "chats" && <SyncSidebarRow />}
    <div key={head.title} className={`cc-list ${slide}`}>
      {!items.length && none && <span className="cc-si none">{none}</span>}
      {name === "chats" ? <ChatScroll>{rows}</ChatScroll> : name === "bots" ? <BotScroll>{rows}</BotScroll> : rows}
    </div>
  </div>;
}

/// The bots, which scroll on their own once the section has a height of its own.
function BotScroll({ children }: { children: ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  useTickScroll(list, ".cc-si", true);
  return <div className="cc-bot-scroll" ref={list}>{children}</div>;
}

/// How many chats show before the list scrolls, under the pinned ones.
const VISIBLE_CHATS = 10;

function ChatScroll({ children }: { children: ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState<ScrollEdges>({ awayFromTop: false, moreBelow: false });
  // A section's heading is the stop for its first chat, so a wheel tick never moves by the heading alone.
  const scrollTo = useTickScroll(list, ".cc-day, :not(.cc-day) + .cc-si", true);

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

    const limitRow = el.querySelectorAll(".cc-chat")[el.querySelectorAll(".cc-chat.pinned").length + VISIBLE_CHATS - 1] ?? null;
    const resize = () => {
      if (limitRow) {
        const height = limitRow.getBoundingClientRect().bottom - el.getBoundingClientRect().top + el.scrollTop;
        if (height > 0) el.style.setProperty("--chats-h", `${height}px`);
      } else {
        el.style.removeProperty("--chats-h");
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
          <span>Newer chats</span>
        </button>
      )}
      <div className="cc-chat-scroll" ref={list}>{children}</div>
    </div>
  );
}

/// The rows a wheel tick steps by: all but the chats their own scrolled list hides.
const SHOWN_ROWS = '.cc-si:not([data-top="away"] .cc-si, [data-bottom="more"] .cc-si:not(.pinned))';

const TOGGLE_KEYS = WINDOWS ? "Ctrl+\\" : "⌘\\";

export function SidebarShell({ host, links, groups, shortcuts, footer, signIn }: { host: HTMLElement; links: SideLink[]; groups: ReactNode; shortcuts?: ReactNode; footer: SideFooter; signIn(): void }) {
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
  useTickScroll(list, SHOWN_ROWS, false);

  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !commandKey(e) || e.shiftKey || e.altKey || e.key !== "\\") return;
      e.preventDefault();
      toggleRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const nav = <div className="cc-grp cc-nav">{links.map(link => <button key={link.label} type="button" className={`cc-si${link.className ? ` ${link.className}` : ""}`} aria-label={link.label} aria-current={link.current ? "true" : undefined} onClick={link.open}><span className="sidebar-icon" style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: link.svg }} /><span className="tt">{link.label}</span>{link.shortcut && <kbd>{link.shortcut}</kbd>}</button>)}</div>;

  return <>
    <div className="cc-head" data-tauri-drag-region="" />
    <div className="cc-brand"><span className="cc-mark"><AvatarFace mood="idle" /><b>Thingy</b></span></div>
    <button type="button" className="cc-si cc-side-toggle" aria-label={label} aria-keyshortcuts={WINDOWS ? "Control+\\" : "Meta+\\"} data-tip-always="" data-keys={TOGGLE_KEYS} aria-expanded={!collapsed} aria-controls="side-content" onClick={toggle}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="3" /><rect className="pane" x="6" y="7" width="6" height="10" rx="1" fill="currentColor" stroke="none" /></svg>
      <span className="tt">{collapsed ? "Expand" : "Collapse"}</span>
    </button>
    {!MOBILE && nav}
    <div ref={list} className="cc-side-list" id="side-content">{MOBILE && nav}{groups}</div>
    <div className="cc-side-bottom">{shortcuts}{footer.dot !== "on" && <div className="cc-foot"><span><span className={`ddot ${footer.dot}`} /> {footer.text}</span>{footer.action === "signin" && <button type="button" className="quiet small" onClick={signIn}>Sign in</button>}</div>}</div>
    <RailTip host={host} />
  </>;
}

interface Tip { text: string; keys: string; top: number; left: number }

/// The label and shortcut of the sidebar button under the pointer or keyboard focus, beside it.
/// Fixed, so the sidebar's scrolling list does not clip it. Names show in the open sidebar, so
/// only the collapse button, a cut name and a bot's description get one there.
function RailTip({ host }: { host: HTMLElement }) {
  const [tip, setTip] = useState<Tip | null>(null);

  useEffect(() => {
    const show = (target: EventTarget | null) => {
      const button = target instanceof Element ? target.closest<HTMLElement>("button:is([aria-label], .cc-bot-open)") : null;
      const rail = host.closest(".cwin")?.classList.contains("side-collapsed") ?? false;
      const name = button?.querySelector<HTMLElement>(".tt") ?? null;
      const cut = !!name && name.scrollWidth > name.clientWidth;
      if (!button || !host.contains(button) || !(rail || cut || button.dataset.tip || button.hasAttribute("data-tip-always"))) { setTip(null); return; }

      const box = button.getBoundingClientRect();
      setTip({ text: (rail ? null : button.dataset.tip) ?? button.getAttribute("aria-label") ?? name?.textContent ?? "", keys: button.dataset.keys ?? button.querySelector("kbd")?.textContent ?? "", top: box.top + box.height / 2, left: box.right + 8 });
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

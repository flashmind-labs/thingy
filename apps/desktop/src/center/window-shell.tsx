// The window as one React tree: the sidebar, the header and the pane. Modules
// draw into named places of it and reach its elements through `windowHost`.
import type { ReactNode } from "react";
import { createStore, useStore } from "zustand";
import { SideGrip } from "./sidewidth.tsx";
import { ImageStudioHost } from "../chat/image-edit-view.tsx";
import { chatModels } from "../chat/model.ts";
import { closePanel, openPanel, panelKind } from "../chat/panel.ts";
import { Icon } from "../ui/icons.tsx";
import { MOBILE } from "../ui/platform.ts";
import { SyncTopPill } from "./sync-status.tsx";

let mobileBackHandler: (() => void) | null = null;
export function setMobileBackHandler(fn: () => void) { mobileBackHandler = fn; }

/// The places of the window that modules fill.
export type ShellPart = "sidebar" | "title" | "date" | "context" | "tools" | "routines" | "credits" | "notices" | "palette";

interface Shell {
  /// Whether the pane shows; false before the first page.
  shown: boolean;
  /// Whether the mobile slide-over sidebar drawer is open.
  drawerOpen: boolean;
  /// Whether the current mobile view is away from Home (shows Back instead of Menu).
  away: boolean;
  parts: Partial<Record<ShellPart, ReactNode>>;
}

export const shell = createStore<Shell>(() => ({ shown: false, drawerOpen: false, away: false, parts: { title: "Thingy" } }));

/// Whether the sidebar is a drawer now. On a wide screen it stays beside the page.
export function sidebarIsDrawer(): boolean {
  return window.matchMedia("(max-width: 720px), (hover: none) and (pointer: coarse)").matches;
}

export function openDrawer() {
  if (!shell.getState().drawerOpen) shell.setState({ drawerOpen: true });
}

export function toggleDrawer() {
  shell.setState(s => ({ drawerOpen: !s.drawerOpen }));
}

export function closeDrawer() {
  if (shell.getState().drawerOpen) shell.setState({ drawerOpen: false });
}

export function isDrawerOpen(): boolean {
  return shell.getState().drawerOpen;
}

/// The window's elements other modules work in.
type Host = "side" | "main" | "pane-box" | "routines" | "credits" | "bell";
const hosts = new Map<Host, HTMLElement>();
const keep = (name: Host) => (el: HTMLElement | null) => { if (el) hosts.set(name, el); else hosts.delete(name); };
const refs = {
  side: keep("side"),
  main: keep("main"),
  paneBox: (el: HTMLElement | null) => { keep("pane-box")(el); adoptBar(el); },
  routines: keep("routines"),
  credits: keep("credits"),
  bell: keep("bell"),
};

/// Moves the page's static `#bar` into the pane box. The bar's modules hold it from
/// before the window renders, so it stays the same element.
function adoptBar(box: HTMLElement | null) {
  const bar = document.getElementById("bar");
  if (box && bar && bar.parentElement !== box) box.append(bar);
}

/// Element `name` of the window. The window renders before any module asks.
export function windowHost(name: Host): HTMLElement {
  const host = hosts.get(name);
  if (!host) throw new Error(`The window has no ${name}`);
  return host;
}

/// Shows Thingy's own browser in the side panel, or closes it. A phone has it only in a
/// chat, whose page it is.
function BrowserButton() {
  const session = useStore(chatModels, chat => chat.session);
  const open = useStore(panelKind, panel => panel.kind === "browser");
  if (MOBILE && session === null) return null;
  return <button type="button" className="cc-top-act" title="Thingy's browser" aria-label="Thingy's browser" aria-pressed={open} onClick={() => { if (open) closePanel(); else openPanel({ kind: "browser", quiet: false }); }}><Icon name="globe" /></button>;
}

export function CenterWindow() {
  const { shown, drawerOpen, away, parts } = useStore(shell);
  const subPage = MOBILE && away;
  return <>
    <div className="cc-drawer-scrim" hidden={!drawerOpen} onClick={closeDrawer} />
    <aside className={`cc-side${drawerOpen ? " drawer-open" : ""}`} id="side" ref={refs.side}>{parts.sidebar}</aside>
    <SideGrip />
    <div className="cc-main" id="main" ref={refs.main}>
      <div className="cc-top" data-tauri-drag-region="">
        {subPage ? <button type="button" className="cc-menu-btn" aria-label="Back" onClick={() => mobileBackHandler?.()}>
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M15 6l-6 6 6 6" />
          </svg>
        </button> : <button type="button" className="cc-menu-btn" aria-label="Menu" aria-expanded={drawerOpen} onClick={toggleDrawer}>
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
            <path d="M4 7h16M4 12h16M4 17h16" />
          </svg>
        </button>}
        <h2 data-tauri-drag-region="" id="title">{parts.title}</h2>
        <small id="date" data-tauri-drag-region="">{parts.date}</small>
        <span id="context" hidden={!parts.context}>{parts.context}</span>
        <span className="tools" id="tools">{parts.tools}</span>
        <span id="chat-routines" className="rt" ref={refs.routines} hidden={!parts.routines}>{parts.routines}</span>
        <span id="credits" className="cr" ref={refs.credits} hidden={!parts.credits}>{parts.credits}</span>
        <BrowserButton />
        <span id="bell" className="nt" ref={refs.bell}>{parts.notices}</span>
        <SyncTopPill />
      </div>
      <ImageStudioHost />
      <div className="cc-box" id="pane-box" hidden={!shown} ref={refs.paneBox} />
    </div>
    <div id="panel-host" className="cc-beside-host" />
    {parts.palette}
  </>;
}

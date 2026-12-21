// The window as one React tree: the sidebar, the header and the pane. Modules
// draw into named places of it and reach its elements through `windowHost`.
import type { ReactNode } from "react";
import { createStore, useStore } from "zustand";
import { SideGrip } from "./sidewidth.tsx";

/// The places of the window that modules fill.
export type ShellPart = "sidebar" | "title" | "date" | "context" | "tools" | "routines" | "credits" | "notices" | "palette";

interface Shell {
  /// Whether the pane shows; false before the first page.
  shown: boolean;
  parts: Partial<Record<ShellPart, ReactNode>>;
}

export const shell = createStore<Shell>(() => ({ shown: false, parts: { title: "Thingy" } }));

/// The window's elements other modules work in.
type Host = "side" | "pane-box" | "routines" | "credits" | "bell";
const hosts = new Map<Host, HTMLElement>();
const keep = (name: Host) => (el: HTMLElement | null) => { if (el) hosts.set(name, el); else hosts.delete(name); };
const refs = {
  side: keep("side"),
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

export function CenterWindow() {
  const { shown, parts } = useStore(shell);
  return <>
    <aside className="cc-side" id="side" ref={refs.side}>{parts.sidebar}</aside>
    <SideGrip />
    <div className="cc-main" id="main">
      <div className="cc-top" data-tauri-drag-region="">
        <h2 data-tauri-drag-region="" id="title">{parts.title}</h2>
        <small id="date" data-tauri-drag-region="">{parts.date}</small>
        <span id="context" hidden={!parts.context}>{parts.context}</span>
        <span className="tools" id="tools">{parts.tools}</span>
        <span id="chat-routines" className="rt" ref={refs.routines} hidden={!parts.routines}>{parts.routines}</span>
        <span id="credits" className="cr" ref={refs.credits} hidden={!parts.credits}>{parts.credits}</span>
        <span id="bell" className="nt" ref={refs.bell}>{parts.notices}</span>
      </div>
      <div className="cc-box" id="pane-box" hidden={!shown} ref={refs.paneBox} />
    </div>
    {parts.palette}
  </>;
}

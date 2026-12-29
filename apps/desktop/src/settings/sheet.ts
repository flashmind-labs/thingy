import { MOBILE, commandKey } from "../ui/platform.ts";
// Settings as a page of the command center window, beside its sidebar; on a phone, a sheet over it.

import { mountSheetFrame, sheetAbove } from "../ui/parts.ts";
import { recordTiming } from "../ui/tauri.ts";
import { PageTiming } from "../center/page-timing.ts";
import { perfLayer, perfOpened } from "../ui/perf.ts";
import { pane } from "../bar/pane.ts";
import { windowHost } from "../center/window-shell.tsx";

import { connectSettingsSheet, settingsClosed, showSettingsPage } from "./settings.ts";
import type { SettingsPlace } from "./settings-nav.ts";
import type { ReactNode } from "react";
import { flushSync } from "react-dom";


/// Settings over the window's page, with its sections on the left. A phone dims the page behind the sheet.
let settingsOpen: { scrim: HTMLElement; keys: (e: KeyboardEvent) => void; back: HTMLElement | null; render(content: ReactNode): void; dispose(): void } | null = null;
const settingsListeners = new Set<() => void>();
const notifySettings = () => { for (const cb of settingsListeners) cb(); };

export function settingsIsOpen(): boolean {
  return settingsOpen !== null;
}

export function onSettingsChange(cb: () => void): () => void {
  settingsListeners.add(cb);
  return () => { settingsListeners.delete(cb); };
}
const settingsTiming = new PageTiming((page, ms) => { if (settingsOpen) { recordTiming("page", page, ms); perfOpened("settings", ms); } });

/// Opens Settings, at `section` when given: a page by name, such as "apps", or a place on one.
export function openSettings(section?: string | SettingsPlace) {
  // Already open: show it there.
  if (settingsOpen) return section && showSettingsPage(section);
  const afterMount = settingsTiming.start("settings");
  perfLayer("settings", true);
  const { root: scrim, sheet, render, dispose } = mountSheetFrame("Settings", "cc-set", {
    host: MOBILE ? document.body : windowHost("main"), modal: MOBILE, scrimClass: MOBILE ? "cc-set-scrim" : "cc-set-scrim cc-set-page",
    onScrim: () => { if (MOBILE) closeSettings(); }, ownKeys: true,
  });
  // The page covers the window's bar, so its top edge moves the window.
  if (!MOBILE) scrim.dataset.tauriDragRegion = "";
  const back = document.activeElement as HTMLElement | null;
  // While open, keys stay in Settings: Esc closes it, and nothing reaches the page behind.
  // The sidebar beside it keeps its own.
  const keys = (e: KeyboardEvent) => {
    if (sheetAbove(scrim)) return;

    if (!MOBILE && e.key !== "Escape" && (commandKey(e) && e.key === "\\" || e.target instanceof Node && windowHost("side").contains(e.target))) return;

    // Esc in an open dropdown closes only the dropdown.
    if (e.key === "Escape" && e.target instanceof Element && e.target.closest("[data-keeps-escape]")) return;

    // Esc on a subpage, such as Apps then Gmail, goes back to its page first.
    if (e.key === "Escape") { e.preventDefault(); if (!pane.settingsBack()) closeSettings(); }
    else if (commandKey(e) && e.key === ",") e.preventDefault();
    else if (e.key === "Tab" && MOBILE) trapTab(e, sheet);
    else if (e.target instanceof Node && sheet.contains(e.target)) return;

    e.stopImmediatePropagation();
  };
  window.addEventListener("keydown", keys, true);
  settingsOpen = { scrim, keys, back, render, dispose };
  notifySettings();
  sheet.focus();
  pane.settings(sheet, section).then(() => { afterMount(); }).catch(e => console.warn("settings:", e));
}

export function closeSettings() {
  if (!settingsOpen) return;
  const { keys, back, dispose } = settingsOpen;
  settingsOpen = null;
  notifySettings();
  perfLayer("settings", false);
  settingsClosed();
  window.removeEventListener("keydown", keys, true);
  dispose();
  if (back?.isConnected) back.focus();
}

/// Keeps Tab inside the sheet.
function trapTab(e: KeyboardEvent, sheet: HTMLElement) {
  const all = [...sheet.querySelectorAll<HTMLElement>("button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [href], [tabindex]:not([tabindex='-1'])")];
  if (!all.length) return;
  const first = all[0], last = all[all.length - 1];
  // Focus lost to the page (a redraw removed it): bring it back in.
  if (!sheet.contains(document.activeElement)) { e.preventDefault(); return (e.shiftKey ? last : first).focus(); }

  if (e.shiftKey && (document.activeElement === first || document.activeElement === sheet)) { e.preventDefault(); last.focus(); }
  else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
}

connectSettingsSheet({
  close: closeSettings,
  show: (_sheet, content) => { const open = settingsOpen; if (open) flushSync(() => open.render(content)); },
});

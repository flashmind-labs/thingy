import { createElement, Fragment } from "react";
import { flushSync } from "react-dom";
// Going to a page of the window, Back and Forward, and the header it draws.
import { invoke, recordTiming } from "../ui/tauri.ts";
import { shownChanged } from "../ui/active.ts";
import { perfOpened, perfView, perfViewOf } from "../ui/perf.ts";
import { type PaneTarget, pane } from "../bar/pane.ts";
import { S } from "../bar/core.ts";
import { assistantHome, pageHidden } from "../settings/subscription.ts";
import { closeSettings, openSettings } from "../settings/sheet.ts";
import { type Location, state } from "./state.ts";
import { paneTitle } from "./pane.ts";
import { ChatTitle } from "./chat-title.tsx";
import { drawSide, reloadChats } from "./sidebar.ts";
import { PageTiming, pageName } from "./page-timing.ts";
import { windowHistory } from "./window-router.ts";
import { placeWindowParts } from "./window-root.ts";
import { closeDrawer, shell, windowHost } from "./window-shell.tsx";
import { closePanel } from "../chat/panel.ts";
import { syncMobileBack } from "./mobile-back.ts";

let currentPage: Location | null = null;
/// Set while ⌘[ or ⌘] moves, so the move is not a new visit.
let moving = false;
const pageTiming = new PageTiming((page, ms) => { recordTiming("page", page, ms); perfOpened(perfViewOf(page), ms); });

/// The page showing, as `go` opens it again.
export function currentLocation(): Location | null {
  return currentPage;
}

/// Shows the window's home: a new chat once signed in, else the page that signs in.
export function goHome(settings: "close" | "keep" = "close"): boolean {
  return go(assistantHome(S.link), settings);
}

/// Goes one page back (⌘[) or forward (⌘]), if there is one; false when there is none.
export function goHistory(forward: boolean): boolean {
  if (!currentPage) return false;
  const page = forward ? windowHistory.forward() : windowHistory.back();
  if (!page) return false;
  moving = true;

  try {
    go(page.target);
  } finally {
    moving = false;
  }

  return true;
}

/// Shows `target` in the pane. Settings, which cover it, close unless the page changes under them.
export function go(target: PaneTarget, settings: "close" | "keep" = "close"): boolean {
  closeDrawer();
  // A link to a page only an account has lands on the page that signs in.
  if (pageHidden(target, state.subscribed)) return goHome(settings);

  // Settings show over the page, which stays as it is until another one opens.
  if (target === "settings") {
    if (!currentPage) goHome();
    openSettings();
    return true;
  }

  if (settings === "close") closeSettings();
  const afterMount = pageTiming.start(pageName(target));
  const previous = currentPage, next: Location = { target };
  if (!moving) { if (previous) windowHistory.visit(previous, next); else windowHistory.start(next); }
  currentPage = next;
  perfView(perfViewOf(pageName(target)));
  flushSync(() => shell.setState({ shown: true }));
  pane.mounted(true);
  const mounted = pane.open(target);
  shownChanged();
  drawTop();
  drawSide();
  syncMobileBack();
  if (previous && JSON.stringify(previous) !== JSON.stringify(next)) {
    // What the side panel shows belongs to the page left.
    closePanel();
    fadeIn(windowHost("pane-box"));
  }
  void Promise.resolve(mounted).then(() => { syncMobileBack(); afterMount(pageName(S.view)); }).catch(e => console.warn("opening a page:", e));
  return true;
}

const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

/// Fades the page in on its box. Opacity only, so popovers measured while it plays land where
/// they belong; it starts half drawn and short, so the page reads as there at once.
function fadeIn(box: HTMLElement) {
  if (reduceMotion.matches || document.hidden) return;
  for (const running of box.getAnimations()) running.cancel();
  box.animate([{ opacity: .5 }, { opacity: 1 }], { duration: 100, easing: "cubic-bezier(.2, .8, .2, 1)" });
}

function renameChat(id: string) {
  return async (title: string) => {
    await invoke("rename_session", { id, title });
    await reloadChats();
  };
}

export function drawTop() {
  syncMobileBack();
  const head = currentPage ? paneTitle() : { title: "Thingy", sub: "", tools: null, chat: null };
  const page = JSON.stringify([currentPage, S.view, S.session]);
  placeWindowParts({
    title: head.chat === null ? head.title || "Thingy" : createElement(ChatTitle, { key: head.chat, title: head.title, save: renameChat(head.chat) }),
    date: head.sub,
    tools: head.tools ? createElement(Fragment, { key: page }, head.tools) : null,
  });
}

// Bridges Android's native back gesture (WebView history popstate) to the
// window's overlays, Settings sheet, mobile sidebar drawer and page history.
import { MOBILE } from "../ui/platform.ts";
import { layerOpen, onLayerChange, popTopLayer } from "../ui/escape.ts";
import { closeSettings, onSettingsChange, settingsIsOpen } from "../settings/sheet.ts";
import { pane } from "../bar/pane.ts";
import { S } from "../bar/core.ts";
import { closeDrawer, isDrawerOpen, shell } from "./window-shell.tsx";
import { windowHistory } from "./window-router.ts";
import { goHistory, goHome } from "./views.ts";

let ignoringPop = 0;
let initialized = false;

function hasSentinel(): boolean {
  const state = window.history.state as { thingyBack?: boolean } | null;
  return state?.thingyBack === true;
}

function awayFromHome(): boolean {
  return S.link === "linked" && (S.view !== "chat" || S.session !== null);
}

export function canHandleBack(): boolean {
  return (
    layerOpen() ||
    settingsIsOpen() ||
    isDrawerOpen() ||
    windowHistory.canGoBack() ||
    awayFromHome()
  );
}

/// Synchronously keeps a single sentinel history entry at the top of the
/// WebView stack whenever back can be handled in-app. Running synchronously
/// inside user-initiated state changes prevents Android WebView's history
/// manipulation intervention from skipping the entry.
export function syncMobileBack() {
  if (!MOBILE || !initialized || typeof window === "undefined") return;
  const needed = canHandleBack();
  const present = hasSentinel();

  if (needed && !present) {
    window.history.pushState({ thingyBack: true }, "");
  } else if (!needed && present) {
    ignoringPop++;
    window.history.back();
  }
}

function handlePopState() {
  if (ignoringPop > 0) {
    ignoringPop--;
    return;
  }

  if (popTopLayer()) {
    syncMobileBack();
    return;
  }

  if (settingsIsOpen()) {
    if (!pane.settingsBack()) closeSettings();
    syncMobileBack();
    return;
  }

  if (isDrawerOpen()) {
    closeDrawer();
    syncMobileBack();
    return;
  }

  if (windowHistory.canGoBack()) {
    goHistory(false);
    syncMobileBack();
    return;
  }

  if (awayFromHome()) {
    goHome();
    syncMobileBack();
  }
}

export function initMobileBack() {
  if (!MOBILE || initialized || typeof window === "undefined") return;
  initialized = true;
  window.addEventListener("popstate", handlePopState);
  onLayerChange(syncMobileBack);
  onSettingsChange(syncMobileBack);
  windowHistory.subscribe(syncMobileBack);
  shell.subscribe((state, prev) => {
    if (state.drawerOpen !== prev.drawerOpen) syncMobileBack();
  });
  syncMobileBack();
}

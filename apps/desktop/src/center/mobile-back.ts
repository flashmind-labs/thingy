// Bridges Android's native back gesture (WebView history popstate) to the
// window's overlays, Settings sheet, mobile sidebar drawer and page history.
import { MOBILE } from "../ui/platform.ts";
import { layerOpen, onLayerChange, popTopLayer } from "../ui/escape.ts";
import { closeSettings, onSettingsChange, settingsIsOpen } from "../settings/sheet.ts";
import { pane } from "../bar/pane.ts";
import { closeDrawer, isDrawerOpen, shell } from "./window-shell.tsx";
import { windowHistory } from "./window-router.ts";
import { goHistory } from "./views.ts";

let pushed = false;
let ignoringPop = 0;
let syncQueued = false;
let initialized = false;

function canHandleBack(): boolean {
  return layerOpen() || settingsIsOpen() || isDrawerOpen() || windowHistory.canGoBack();
}

export function syncMobileBack() {
  if (!MOBILE || !initialized || syncQueued || typeof window === "undefined") return;
  syncQueued = true;
  queueMicrotask(() => {
    syncQueued = false;
    const needed = canHandleBack();
    if (needed && !pushed) {
      window.history.pushState({ thingyBack: true }, "");
      pushed = true;
    } else if (!needed && pushed) {
      pushed = false;
      ignoringPop++;
      window.history.back();
    }
  });
}

function handlePopState() {
  if (ignoringPop > 0) {
    ignoringPop--;
    return;
  }
  pushed = false;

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

  goHistory(false);
  syncMobileBack();
}

export function initMobileBack() {
  if (!MOBILE || initialized || typeof window === "undefined") return;
  initialized = true;
  window.addEventListener("popstate", handlePopState);
  onLayerChange(syncMobileBack);
  onSettingsChange(syncMobileBack);
  shell.subscribe((state, prev) => {
    if (state.drawerOpen !== prev.drawerOpen) syncMobileBack();
  });
  syncMobileBack();
}

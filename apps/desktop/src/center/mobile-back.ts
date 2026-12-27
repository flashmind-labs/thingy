// Bridges Android's native back gesture to the window's overlays, Settings
// sheet, mobile sidebar drawer and page history. Uses the native Android
// OnBackPressedCallback bridge when running inside the Tauri Android app, and
// falls back to a history sentinel in mobile browsers.
import { MOBILE } from "../ui/platform.ts";
import { layerOpen, onLayerChange, popTopLayer } from "../ui/escape.ts";
import { closeSettings, onSettingsChange, settingsIsOpen } from "../settings/sheet.ts";
import { pane } from "../bar/pane.ts";
import { S } from "../bar/core.ts";
import { closeDrawer, isDrawerOpen, setMobileBackHandler, shell } from "./window-shell.tsx";
import { windowHistory } from "./window-router.ts";
import { currentLocation, go, goHome } from "./views.ts";

interface AndroidBackBridge {
  setEnabled(enabled: boolean): void;
}

declare global {
  interface Window {
    __thingyAndroidBack?: AndroidBackBridge;
    __thingyHandleBack?: () => void;
  }
}

let ignoringPop = 0;
let initialized = false;

function androidBridge(): AndroidBackBridge | null {
  return typeof window !== "undefined" ? window.__thingyAndroidBack ?? null : null;
}

function hasSentinel(): boolean {
  const state = window.history.state as { thingyBack?: boolean } | null;
  return state?.thingyBack === true;
}

export function awayFromHome(): boolean {
  if (S.link !== "linked") return false;
  const loc = currentLocation();
  if (loc) {
    const t = loc.target;
    if (t !== null && typeof t === "object" && "chat" in t) {
      return t.chat.session !== null || S.session !== null;
    }
    return true;
  }
  return S.view !== "chat" || S.session !== null;
}

export function canHandleBack(): boolean {
  return (
    layerOpen() ||
    settingsIsOpen() ||
    isDrawerOpen() ||
    awayFromHome()
  );
}

/// Keeps the native Android back callback (or browser history sentinel) in sync
/// with whether back can be handled in-app.
export function syncMobileBack() {
  if (!MOBILE || !initialized || typeof window === "undefined") return;
  const away = awayFromHome();
  if (shell.getState().away !== away) shell.setState({ away });
  const needed = canHandleBack();
  const bridge = androidBridge();
  if (bridge) {
    bridge.setEnabled(needed);
    return;
  }

  // The browser goes back later: the entry still shows until then, and going
  // back for it again would leave the app. The pop syncs once more.
  if (ignoringPop > 0) return;

  const present = hasSentinel();
  if (needed && !present) {
    window.history.pushState({ thingyBack: true }, "");
  } else if (!needed && present) {
    ignoringPop++;
    window.history.back();
  }
}

function handleBackAction() {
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

  if (awayFromHome()) {
    if (S.view === "appperms" || S.view === "mcp") go("apps");
    else if (S.view === "rnew") go("routines");
    else goHome();
    syncMobileBack();
  }
}

function handlePopState() {
  if (ignoringPop > 0) {
    ignoringPop--;
    syncMobileBack();
    return;
  }

  handleBackAction();
}

export function initMobileBack() {
  if (!MOBILE || initialized || typeof window === "undefined") return;
  initialized = true;
  window.__thingyHandleBack = handleBackAction;
  setMobileBackHandler(handleBackAction);
  window.addEventListener("popstate", handlePopState);
  onLayerChange(syncMobileBack);
  onSettingsChange(syncMobileBack);
  windowHistory.subscribe(syncMobileBack);
  shell.subscribe((state, prev) => {
    if (state.drawerOpen !== prev.drawerOpen) syncMobileBack();
  });
  syncMobileBack();
}

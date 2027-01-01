// The window renders first, so modules that load after it find its elements.
import "./window-root.ts";
import "../chat/diagrams.ts";
// center/: the main window: sidebar, pane, palette, notifications and the
// window's shared state (state.ts). Entry: this file (dist/center.js).
import "../ui/window-defaults.ts";
import "../ui/zoom.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { initPalette, openPalette } from "./palette.ts";
import { pane } from "../bar/pane.ts";
import { type LinkState, S, type View } from "../bar/core.ts";
import type { Status } from "../bar/views.ts";
import { mountNotices } from "./notices.ts";
import { mountCredits } from "./credits.ts";
import { mountContext } from "./context.ts";
import { mountChatRoutines } from "./chat-routines.ts";
import { mountMacAccess, openMacAccess } from "./mac-access.tsx";
import { pageHidden } from "../settings/subscription.ts";
import { windowCommand } from "../ui/windowkeys.ts";
import { state } from "./state.ts";
import { currentLocation, go, goHistory, goHome } from "./views.ts";
import { reloadGroup, paneOn, reloadChats, archiveOpenChat, newBot, sidebarChats } from "./sidebar.ts";
import { openNewWindow, readPending, showPending } from "./pane.ts";
import { openSettings, closeSettings } from "../settings/sheet.ts";
import { selectPage } from "../settings/settings-nav.ts";
import { openChatPicture } from "../chat/image-edit-view.tsx";
import { placeOf } from "../settings/settings-index.ts";
import { askRoutines } from "../lists/routines.ts";
import { askSkill } from "../lists/skills.ts";
import { mountServerConnection } from "../ui/server-connection.tsx";
import { followChatSync, resetChatSync } from "./sync-status.tsx";
import { followSkin } from "../ui/skin.ts";
import { openReport } from "../report/report.ts";
import { openGivenLink } from "../share/incoming-view.tsx";
import { followLinks, loadShares, mountShares } from "../share/shares.ts";
import { toggleShortcuts } from "../ui/shortcutsheet.tsx";
import { guardClicks } from "../ui/clickguard.ts";
import { dialogOpen } from "../ui/parts.ts";
import { AMBIENT_MS, ambient } from "../ui/active.ts";
import { MOBILE } from "../ui/platform.ts";
import { initTouch } from "../ui/touch.ts";
import { initMobileBack } from "./mobile-back.ts";
import { initMobileSwipe } from "./mobile-swipe.ts";
import { closeConnect, onConnected, openConnect } from "../connect/connect.ts";
import { continueIntro, introduceOnceConnected, onIntroduced } from "../intro/intro.tsx";

if (MOBILE) document.documentElement.dataset.mobile = "1";
initTouch();
followSkin();
guardClicks();
mountServerConnection();
followChatSync();
mountNotices();
mountShares();
mountCredits();
mountContext();
mountChatRoutines();
if (!MOBILE) mountMacAccess();
initPalette({
  go, ask: askThingy, settings: openSettings, newBot: newBot.run, archiveChat: archiveOpenChat,
  newWindow: () => openNewWindow(),
  report: () => openReport(document.body), shortcuts: () => toggleShortcuts(), macAccess: openMacAccess,
});
initMobileBack();
initMobileSwipe();

// ---------- Keys ----------

document.addEventListener("keydown", e => {
  const command = windowCommand(e, state.subscribed);
  if (!command) return;
  e.preventDefault();

  switch (command.kind) {
    case "history": return goHistory(command.forward);
    case "close": return closeWindow();
    case "archive": if (!e.repeat && !dialogOpen()) archiveOpenChat(); return;
    case "new-window": if (!e.repeat && !MOBILE) openNewWindow(); return;
    case "blocked": return;
    case "palette": return openPalette();
    case "settings": return openSettings();
    case "shortcuts": return toggleShortcuts();
    case "pane": return go(command.view);
  }
});

// A mouse's back (3) and forward (4) side buttons step like ⌘[ and ⌘]; the webview does not navigate itself.
for (const type of ["mousedown", "mouseup"] as const) document.addEventListener(type, e => {
  if (e.button !== 3 && e.button !== 4) return;
  e.preventDefault();
  if (type === "mouseup" && !dialogOpen()) goHistory(e.button === 4);
}, true);

pane.connect({
  openSettings,
  openShortcuts() {
    closeSettings();
    toggleShortcuts();
  },
  openMacAccess() {
    closeSettings();
    openMacAccess();
  },
  openReport() {
    closeSettings();
    openReport(document.body);
  },
  openConnect() {
    closeSettings();
    openConnect();
  },
  settingsAway(view) {
    closeSettings();
    if (view) go(view);
  },
  openChat(id) {
    go({ chat: { session: id } });
  },
  openMention(mention) {
    switch (mention.kind) {
      case "chat": return go({ chat: { session: mention.id } });
      case "routine": askRoutines({ kind: "row", id: mention.id }); return go("routines");
      case "skill": askSkill(mention.id); return go("skills");
      case "app": return openSettings(placeOf(selectPage("apps"), mention.name ? [mention.name] : []));
      case "person": return go("profile");
      case "picture": return openChatPicture(mention.id);
      case "model": return openSettings(placeOf(selectPage("models"), []));
    }
  },
  sidebarChats,
  escapeAtRoot() {
    if (!goHistory(false)) closeWindow();
  },
});

function closeWindow() {
  invoke("center_close_window").catch(() => window.close());
}

/// A new chat that starts with `prompt`, from the palette's ⌘↵ or another window.
export function askThingy(prompt: string) {
  go({ chat: { session: null } });
  pane.compose(prompt).catch(e => console.warn("asking Thingy:", e)).finally(reloadChats);
}

/// Reads whether this app is signed in, so the first page and the sidebar know.
async function readStatus() {
  const status = await invoke<Status>("status").catch(() => null);
  state.subscribed = status?.link === "linked";
  if (status) S.link = status.link;
  S.signedOut = status?.signed_out ?? false;
  S.server = status?.server ?? false;
  S.live = status?.live ?? false;
  for (const name of ["dashboards", "chats", "bots", "views"]) reloadGroup(name);
  // No server address yet: the window asks for the assistant's.
  if (status?.needs_address === true) {
    introduceOnceConnected();
    openConnect();
  } else if (state.subscribed) void continueIntro();
  void loadShares();
}

/// Pane views that sign this app in.
const SIGN_IN_VIEWS = new Set<View>(["link", "starting", "joincode", "joining"]);

// Signing in or out changes what the window shows.
listen<LinkState>("link-state", e => linkChanged(e.payload));
function linkChanged(link: LinkState) {
  S.link = link;
  const now = link === "linked";
  if (!now) resetChatSync();
  if (now === state.subscribed) return;
  state.subscribed = now;
  for (const name of ["dashboards", "chats", "bots", "views"]) reloadGroup(name);
  const page = currentLocation();
  if (!page) return;

  // Signed in from the page that signs in: the chat is the home now. Signed out on a page that
  // needs the account: the page that signs in.
  const on = paneOn();
  const shown = on.session ? { chat: { session: on.session } } : page.target;
  if (now ? on.view !== null && SIGN_IN_VIEWS.has(on.view) : pageHidden(shown, false)) goHome("keep");
}

// The connect screen connected: the app is its assistant's owner, signed in.
onConnected(() => {
  S.server = true;
  S.signedOut = false;
  linkChanged("linked");
  void continueIntro();
});
onIntroduced(() => go({ chat: { session: null } }));
// Connected, here or by a `thingy://assistant` link. Another assistant than before has other
// chats, so the window starts again on it.
listen<boolean>("assistant-connected", e => { if (e.payload === true) location.reload(); else closeConnect(); });
listen<string>("assistant-failed", e => openConnect(e.payload));
listen<string>("assistant-invited", e => openConnect("", e.payload));

// The chat rows follow other devices at most once a second.
const chatsChanged = ambient(reloadChats, AMBIENT_MS);
for (const name of ["sessions-changed", "reconnected"]) listen(name, () => chatsChanged());

// A reload starts with no chat open, as the window just opened does. The first page is what
// the bar or the tray asked for, else the home.
void Promise.all([readPending(), readStatus(), invoke("new_chat").catch(() => {})]).then(([pending]) => { showPending(pending, true); followLinks(openGivenLink); });

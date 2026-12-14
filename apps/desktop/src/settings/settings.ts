// settings/: the Settings pages (general, appearance, models, apps, the server)
// and the window's sheet (sheet.ts). Entry: this file.
import { createElement, createRef, type ReactNode, type ReactElement } from "react";
import { flushSync } from "react-dom";
import { AppsOverview } from "./overview-view.tsx";
import { ModelSettingsView } from "./model-settings-view.tsx";
import { ServerView } from "./server-view.tsx";
import { GeneralView } from "./general-view.tsx";
import { AppearanceView } from "./local-view.tsx";
import { SettingsBreadcrumb, SettingsNavigation, SettingsShell, SettingsSection, SettingsHost, SettingsFailure, SettingsLoading, Mounted } from "./settings-shell-view.tsx";
import type { PanePage } from "../bar/pane.ts";

import { A, type App, appsIn, appsOut, type AppsView, loadApps, renderAppPermissions, renderApps, renderMcpServer } from "./apps.ts";
import { toWindow } from "../chat/chat.ts";
import { bar, type LinkState, S, windowHooks } from "../bar/core.ts";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { hintModel, refreshHints } from "../bar/hints.ts";
import { renderInvitePhone } from "../bar/link.ts";
import { back, fitPath, isPage, openSub, pageLabel, recallPath, rememberPath, samePath, selectPage, type SettingsPage, type SettingsPath, type SettingsSub } from "./settings-nav.ts";
import { canPickModel, type Models, type Thinking, MODELS } from "./model.ts";
import { show } from "../bar/views.ts";
import { type Reach } from "./server-state.ts";

import { invoke, listen } from "../ui/tauri.ts";
import { toggleShortcuts } from "../ui/shortcutsheet.tsx";
import { latest, STALE } from "../ui/active.ts";

/// What a new notice does while you are at this Mac (NoticeVoice).
export type NoticeVoice = "ask" | "aloud" | "off";

/// This Mac's own settings (`settings`).
export interface MacSettings {
  /// The name this Mac links with.
  name: string;
  version: string;
  autostart: boolean;
  notice_voice: NoticeVoice;
  /// In live mode a pause sends, rather than only "send".
  send_on_pause: boolean;
}
/// A device on the account (DeviceView).
export interface Device {
  id: string;
  name: string;
  kind: "phone" | "desktop";
  /// The device that made the account, which links and removes others.
  primary: boolean;
  this_device: boolean;
}

/// The devices Settings lists, and whether the server they came from answered (`list_devices`).
interface DeviceList {
  devices: Device[];
  server: Reach;
}

/// Settings: drawn at once from what this Mac knows (its own settings and the
/// last devices and apps seen), then each server-backed section fills
/// in on its own as its call answers.
export const SET: {
  root: HTMLElement | null;
  token: number;
  devices: Device[] | null;

  /// The question the section asks before it acts.
  confirm: false | "unlink" | "signout";
  /// Whether the server answered the last list of devices; null before it did.
  reach: Reach | null;
  modelsError?: boolean;
  path: SettingsPath | null;
  local: { set: MacSettings; linked: boolean } | null;
} = { root: null, token: 0, devices: null, confirm: false, reach: null, path: null, local: null };

/// Draws Settings into `root` (the window's sheet), or the bar when none.
/// The sheet opens on `page` when given, else on the page picked last.
export async function renderSettings(confirm: false | "unlink" | "signout" = false, root?: HTMLElement, page?: string) {
  // A new sheet starts on `page`, or where the last one was left.
  if (root !== undefined && root !== SET.root) SET.path = isPage(page) ? selectPage(page) : recallPath(store());
  if (root !== undefined) SET.root = root;
  else if (SET.root && !SET.root.isConnected) SET.root = null;
  // The window shows Settings as its sheet, never as a page of the pane.
  if (!SET.root && windowHooks) return windowHooks.openSettings();
  if (!SET.root) S.view = "settings";
  if (root && shownSheet !== root) showSheet(root, createElement(SettingsLoading));
  SET.confirm = confirm;
  const token = ++SET.token;
  const alive = () => SET.token === token && setShown();
  // Local: answered by this Mac, never the server.
  const got = await invoke<MacSettings>("settings").catch((e: unknown) => e);
  if (!alive()) return;

  if (got instanceof Error || typeof got !== "object") {
    SET.local = null;
    renderedPath = null;
    leavePage();
    if (SET.root) showSheet(SET.root, createElement(SettingsFailure, { error: String(got) }));
    else flushSync(() => openBarPage(() => { barSettings = null; }).show({ view: "settings-failure", error: String(got) }));
    return;
  }

  // What `settings` answered: an object that is not an Error.
  const set = got as MacSettings;
  const linked = S.link === "linked";
  SET.local = { set, linked };

  if (SET.root) {
    drawSheet();
  } else {
    barSettings ??= openBarPage(() => { barSettings = null; });
    drawBarSettings();
  }

  // The server's parts, side by side; each fills its section as it answers.
  if (linked) loadServerParts(alive);
}

/// The subscription's parts of Settings, which fill their sections as each answers.
function loadServerParts(alive: () => boolean) {
  invoke<DeviceList>("list_devices").then(d => { SET.devices = d.devices; SET.reach = d.server; }, e => { console.warn(e); SET.devices ??= []; SET.reach = "unreachable"; })
    .then(() => { if (alive()) redrawSettings(); });
  modelRead.run(invoke<Models>("get_models")).then(m => {
    if (m === STALE) return false;
    MODELS.info = m;
    SET.modelsError = false;
    return true;
  }, e => { console.warn(e); SET.modelsError = !MODELS.info; return true; })
    .then(current => {
      if (!alive() || !current) return;
      // A server with no choices to offer leaves the section out.
      if (SET.root && SET.path?.page === "models") return drawSheet();
      redrawSettings();
    });
  invoke<App[]>("list_apps").then(a => { A.apps = a; }, () => { A.apps ??= []; })
    .then(() => {
      if (alive()) redrawSettings();
    });
}

/// Draws Settings again where it is shown, the sheet or the bar.
export function redrawSettings() {
  if (!setShown()) return;
  if (SET.root) drawChrome();
  else drawBarSettings();
}

export const setRoot = () => SET.root ?? bar;
/// The sheet is open, or the bar still shows Settings.
export const setShown = () => SET.root ? SET.root.isConnected : S.view === "settings";

/// Apps in the sheet renders here through its owner, as the host's children.
export interface SettingsContentOwner {
  show(content: ReactElement): void;
  remove(): void;
}
let appsContent: ReactElement | null = null;
const contentOwner: SettingsContentOwner = {
  show(content) { appsContent = content; drawChrome(); },
  remove() { if (!appsContent) return; appsContent = null; drawChrome(); },
};

/// The pages the sheet lists now.
const sheetPages = () => SET.local ? settingsSections(SET.local.linked, true).map(([id]) => id) : [];

/// The box of a page whose own code draws it.
const pageHost = createRef<HTMLDivElement>();

/// The sheet's frame, which Settings renders its content in. The window
/// hands it over (sheet.ts), so the bar never loads the window's modules.
export interface SettingsSheetOwner { show(sheet: HTMLElement, content: ReactNode): void }
let sheetOwner: SettingsSheetOwner | null = null;
export function connectSettingsSheet(owner: SettingsSheetOwner) { sheetOwner = owner; }

// `shownSheet` is the sheet Settings is drawn in.
let renderedPath: SettingsPath | null = null;
let shownSheet: HTMLElement | null = null;
function showSheet(sheet: HTMLElement, content: ReactNode) {
  shownSheet = sheet;
  sheetOwner?.show(sheet, content);
}
function renderShell(sheet: HTMLElement, pages: SettingsPage[], path: SettingsPath, version: string) {
  const openPage = (page: SettingsPage) => goTo(selectPage(page));
  showSheet(sheet, createElement(SettingsShell, {
    navigation: createElement(SettingsNavigation, { pages, path, version, subs: subEntries, pageName: settingsPageLabel, subName: subLabel, count: navCount, openPage, openSub: (sub: SettingsSub) => goTo(openSub(sub)) }),
    breadcrumb: createElement(SettingsBreadcrumb, { path, page: settingsPageLabel(path.page), sub: path.sub ? subLabel(path.sub) : null, openPage }),
    children: settingsSections(SET.local?.linked ?? false, true).find(([page]) => page === path.page)?.[1] ?? null,
  }));
}

/// The sheet closed: its pages stop drawing; its content goes with its frame.
export function settingsClosed() {
  if (!shownSheet) return;
  shownSheet = null;
  renderedPath = null;
  leavePage();
}
/// Draws the sheet's current page while keeping its navigation mounted.
function drawSheet() {
  const el = SET.root, local = SET.local;
  if (!el || !local) return;
  const sections = settingsSections(local.linked, true);
  const shown = sections.map(([id]) => id);
  const path = SET.path = fitPath(SET.path ?? recallPath(store()), shown, subExists);
  rememberPath(store(), path);
  const changed = shownSheet !== el || !renderedPath || !samePath(renderedPath, path);
  const previousFocus = document.activeElement instanceof HTMLElement && el.contains(document.activeElement) ? document.activeElement : null;
  const focus = focusKey(el);
  if (changed) leavePage();
  renderShell(el, shown, path, local.set.version);
  if (changed) mountPage(path);
  renderedPath = path;
  if (previousFocus?.isConnected) previousFocus.focus({ preventScroll: true });
  else if (focus) refocus(el, focus);
}
function drawChrome() {
  const el = SET.root, path = SET.path, local = SET.local;
  if (!el?.isConnected || !path || !local) return;
  renderShell(el, sheetPages(), path, local.set.version);
}

/// Shows `path` in the sheet.
function goTo(path: SettingsPath) {
  if (!SET.root?.isConnected) return;
  if (SET.path && samePath(SET.path, path)) return;
  SET.path = path;
  drawSheet();
}

/// A page drawn by its own code opened `sub` (null: its page) under `page`.
function follow(page: SettingsPage, sub: SettingsSub | null) {
  if (!SET.root?.isConnected) return;
  const path = sub ? openSub(sub) : selectPage(page);
  if (SET.path && samePath(SET.path, path)) return;
  SET.path = path;
  renderedPath = path;
  rememberPath(store(), path);
  drawChrome();
}

/// The open sheet shows `page`, such as "apps".
export function showSettingsPage(page: string) {
  if (isPage(page)) goTo(selectPage(page));
}

/// Esc in the sheet: from a subpage back to its page. False when on a page.
export function settingsBack() {
  if (!SET.root?.isConnected || !SET.path) return false;
  const to = back(SET.path);
  if (!to) return false;
  goTo(to);
  return true;
}

/// Stops the pages that draw themselves from drawing into the sheet.
function leavePage() {
  appsWaiting = false;
  appsRead.cancel();
  appsOut();
}

const followApps = (view: AppsView, id: string | null) =>
  follow("apps", view === "apps" || !id ? null : { kind: view === "mcp" ? "mcp" : "app", id });

/// Draws the page of `path` that its own code draws, into its box.
function mountPage(path: SettingsPath) {
  const sub = path.sub;

  if (path.page !== "apps") return;
  appsIn(followApps, contentOwner);
  return openApps(sub);
}

/// Apps, or one connected app or server of it. A remembered one waits for
/// the list; one gone since shows the list.
let appsWaiting = false;
const appsRead = latest();
async function openApps(sub: SettingsSub | null) {
  if (!sub) return renderApps();
  const app = () => A.apps?.find(a => a.slug === sub.id && a.connected);
  const server = () => A.servers?.find(s => s.id === sub.id && s.connected);

  if (!(sub.kind === "app" ? app() : server())) {
    appsWaiting = true;
    drawChrome();
    if (await appsRead.run(loadApps()) === STALE || !SET.path?.sub || !samePath(SET.path, openSub(sub))) return;
    appsWaiting = false;
    drawChrome();
  }

  const picked = sub.kind === "app" ? app() : server();
  if (!picked) return goTo(selectPage("apps"));
  return "slug" in picked ? renderAppPermissions(picked) : renderMcpServer(picked);
}

let barSettings: BarPageSlot | null = null;
function drawBarSettings() {
  const current = barSettings, local = SET.local;
  if (!current || !local) return;
  const sections = settingsSections(local.linked, false).map(([, content]) => content);
  flushSync(() => current.show({ view: "settings", props: { version: local.set.version, sections, hints: hintModel([["esc", "close"]]) } }));
}

/// The sections of Settings, in order, each with the page it is.
function settingsSections(linked: boolean, sheet: boolean): [SettingsPage, ReactElement][] {
  const sec = (page: LocalView & SettingsPage, title: string) => createElement(SettingsSection, { key: page, page, title, children: localView(page) });
  const host = (page: SettingsPage) => createElement(SettingsHost, { key: page, page, loading: page === "apps" && appsWaiting, hostRef: pageHost, children: page === "apps" ? appsContent : null });
  const out: [SettingsPage, ReactElement][] = [["general", sec("general", "General")], ["appearance", sec("appearance", "Appearance")]];
  const server: [SettingsPage, ReactElement] = ["devices", sec("devices", "Thingy server")];
  if (!linked) return S.server ? [...out, server] : out;
  if (!MODELS.info || canPickModel()) out.push(["models", sec("models", "Models")]);
  out.push(["apps", sheet ? host("apps") : sec("apps", "Apps")], server);
  return out;
}

/// What a subpage is called in the breadcrumb and the left pane.
function subLabel(sub: SettingsSub) {
  if (sub.kind === "app") return A.apps?.find(a => a.slug === sub.id)?.name ?? sub.id;
  return A.servers?.find(s => s.id === sub.id)?.name ?? "MCP server";
}

/// Whether a remembered subpage still has something to show. Lists not
/// read yet say yes; the page itself checks once they come.
function subExists(sub: SettingsSub) {
  if (sub.kind === "app") return !A.apps || A.apps.some(a => a.slug === sub.id && a.connected);
  return !A.servers || A.servers.some(s => s.id === sub.id && s.connected);
}

/// The subpages a page lists under it in the left pane, once picked.
function subEntries(page: SettingsPage): SettingsSub[] {
  if (page === "apps") return (A.apps ?? []).filter(a => a.connected).map(a => ({ kind: "app", id: a.slug }));
  return [];
}

/// A count beside a page in the left pane, such as connected apps.
function navCount(page: SettingsPage) {
  return (page === "apps" ? A.apps?.filter(app => app.connected).length : 0) ?? 0;
}
const settingsPageLabel = pageLabel;

/// localStorage, or null where it cannot be reached.
function store() {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/// Leaves Settings for another page: in the window the sheet closes and
/// the pane shows it.
function setAway(view: PanePage, inBar: () => unknown) {
  if (SET.root && windowHooks) return windowHooks.settingsAway(view);
  inBar();
}

const generalPending = new Set<string>();

/// What a Settings section shows, drawn fresh from the module state on each render.
type LocalView = "general" | "appearance" | "devices" | "models" | "apps";
/// Settings' Change beside the assistant, where the window can show the connect screen: the
/// bar has none.
function connectChange(): (() => void) | null {
  const hooks = windowHooks;
  return hooks ? () => hooks.openConnect() : null;
}

function localView(kind: LocalView): ReactNode {
  const local = SET.local;
  switch (kind) {
    case "general": return local ? createElement(GeneralView, {
      settings: local.set, server: S.server, busy: generalPending,
      autostart: (enabled: boolean) => void changeGeneral("autostart", "set_autostart", { enabled }),
      voice: (choice: NoticeVoice) => void changeGeneral("voice", "set_notice_voice", { choice }),
      pause: (enabled: boolean) => void changeGeneral("pause", "set_send_on_pause", { enabled }),

      shortcuts: () => windowHooks ? windowHooks.openShortcuts() : toggleShortcuts(),
      report: () => windowHooks ? windowHooks.openReport() : toWindow("report"),
    }) : null;
    case "appearance": return createElement(AppearanceView);

    case "devices": return local ? createElement(ServerView, {
      settings: local.set, devices: SET.devices, link: S.link, signedOut: S.signedOut, reach: SET.reach,
      refresh: () => void renderSettings(), invite: () => setAway("invite", renderInvitePhone),
      away: () => { if (SET.root) windowHooks?.settingsAway(null); show(null); },
      change: connectChange(),
    }) : null;
    case "models": return createElement(Mounted, { entered: modelsEntered, left: modelsLeft, children: createElement(ModelSettingsView, {
      model: MODELS.info, failed: !!SET.modelsError, busy: modelSettingsBusy, error: modelSettingsError,
      pick: (id: string) => void setModelChange("set_model", { id }),
      auto: (enabled: boolean) => void setModelChange("set_auto_model", { enabled }),
      thinking: (level: Thinking) => void setModelChange("set_thinking", { level }),
    }) });
    case "apps": return createElement(AppsOverview, { apps: A.apps, open: () => setAway("apps", renderApps) });

  }
}

async function changeGeneral(key: string, command: string, args: Record<string, unknown>) {
  if (generalPending.size) return;
  generalPending.add(key);
  redrawSettings();
  try {
    try { await invoke(command, args); } catch (error) { console.warn(error); }
    if (setShown()) await renderSettings();
  } finally {
    generalPending.delete(key);
    redrawSettings();
  }
}

// `modelsMount` counts each time the Models section comes or goes, so an
// error answered after it left is dropped with it. A change makes a list of
// models read before or during it stale.
let modelSettingsBusy = false, modelSettingsError = "", modelsMount = 0;
const modelRead = latest();
const modelsEntered = () => { modelsMount++; };
const modelsLeft = () => { modelsMount++; modelSettingsError = ""; };
async function setModelChange(command: string, args: Record<string, unknown>) {
  if (modelSettingsBusy) return;
  const mount = modelsMount;
  modelSettingsBusy = true; modelSettingsError = ""; modelRead.cancel();
  redrawSettings();
  try {
    MODELS.info = await invoke<Models>(command, args);
    SET.modelsError = false;
    refreshHints();
  } catch (error) { if (mount === modelsMount) modelSettingsError = String(error); }
  finally { modelRead.cancel(); modelSettingsBusy = false; redrawSettings(); }
}

// The data attributes that name a Settings control when it has no id.
const FOCUS_KEYS = ["remove", "vn", "pause", "allow", "goto", "sub", "setlevel"];

/// What has focus inside `box`, as a selector that finds it again after
/// a redraw; null when focus is elsewhere.
function focusKey(box: HTMLElement) {
  const a = document.activeElement as HTMLElement | null;
  // A button disabled while it waited drops focus to the body; in the
  // sheet that would let Tab reach the page behind.
  if (!a || a === document.body) return box.closest(".cc-set") ? "*" : null;
  if (a === box || !box.contains(a)) return null;
  if (a.id) return `#${CSS.escape(a.id)}`;
  if (a.matches('#skillSyncSetting [role="switch"]')) return '#skillSyncSetting [role="switch"]';
  if (a.dataset.skinPick) return `[data-skin-pick="${CSS.escape(a.dataset.skinPick)}"]`;
  const k = FOCUS_KEYS.find(k => k in a.dataset);
  return k ? `[data-${k}="${CSS.escape(a.dataset[k]!)}"]` : "*";
}

/// Puts focus back after a redraw, on the same control when it is still
/// there, else on the sheet, so Tab never lands on the page behind.
function refocus(box: HTMLElement, key: string) {
  const again = key === "*" ? null : box.querySelector<HTMLButtonElement>(key);
  if (again && !again.disabled) return again.focus();
  (box.closest<HTMLElement>(".cc-set") || box).focus();
}

// Coming back to the app reads Settings again, unless a question waits on an answer.
window.addEventListener("focus", () => {
  const $set = (sel: string) => setRoot().querySelector<HTMLInputElement>(sel);
  if (setShown() && !$set("#unlinkYes") && !$set("#signOutYes")) renderSettings();
});

// Signing in or out changes which pages Settings has. The state is taken here too, so the
// redraw never reads what the bar's own listener has not stored yet.
listen<boolean>("signed-out", e => { S.signedOut = e.payload; });
listen<LinkState>("link-state", e => { S.link = e.payload; if (setShown()) renderSettings(); });

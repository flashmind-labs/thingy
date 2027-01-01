// settings/: the Settings pages (general, appearance, models, apps, the server)
// and the window's sheet (sheet.ts). Entry: this file.
import { createElement, type ReactNode, type ReactElement } from "react";
import { flushSync } from "react-dom";
import { AppsOverview } from "./overview-view.tsx";
import { AppLogo, ServerIcon } from "./apps-list-view.tsx";
import { ServerView } from "./server-view.tsx";
import type { VoiceJob, VoiceModels } from "./voice-models-state.ts";
import type { VoiceSaving } from "./voice-models-view.tsx";
import { ComputerView, GeneralView, VoiceView } from "./general-view.tsx";
import { parseRecallSensitivity, RECALL_SENSITIVITY_EVENT, type RecallSensitivity } from "../chat/memory-preview.tsx";
import { AppearanceView } from "./local-view.tsx";
import { ModelsView, ServiceKeys, type ModelNote, type ModelTesting } from "./models-view.tsx";
import type { DirectKey } from "./provider-accounts.tsx";
import { DIRECT_CHAT_SERVICES, MODEL_PROVIDER_SERVICES, directChats, settingOf, type DirectChatService, type FirecrawlIntegration, type JobThinking, type ListedModel, type ModelProviderAuth, type ModelTest, type ModelUse, type OwnerModelChoices, type OwnerModels, type ProviderAuthStatus, type ServerKeysStatus, type ServerServiceKey } from "./models-state.ts";
import type { LanguageCode, SpeakingLanguages } from "./speaking-state.ts";
import { downloadsLater, type PhoneDictation, type PhoneDictationSaving, type SpeechLanguage } from "./phone-dictation-state.ts";
import type { CompactionSettings } from "./compaction-state.ts";
import { MOVE_POLL_MS, pickerLocked, type EmbeddingSettings } from "./embedding-state.ts";
import { parseBackendSettings, type MemoryBackendSettings } from "../lists/memory-backend-state.ts";
import { M, loadMemories, resetMemoriesForBackend } from "../lists/memories.ts";
import { dateValue } from "../lists/routines.ts";
import { type MacAccess } from "./mac-settings-state.ts";
import { SecretsView } from "./secrets-view.tsx";
import type { Secret } from "./secrets-state.ts";
import { InstructionsView } from "./instructions-view.tsx";
import { WebhooksView } from "./webhooks-view.tsx";
import type { WebhooksState } from "./webhooks-state.ts";
import { ListenersView } from "./listeners-view.tsx";
import type { Listener } from "./listeners-state.ts";
import { PeopleView } from "./people-view.tsx";
import type { People } from "./people-state.ts";
import { UsageView } from "./usage-view.tsx";
import { NEW_USAGE, spanStarts, withOlder, zoomStarts, type AgentLogPage, type AgentMetrics, type Loaded, type UsageAsk, type UsageBreakdown, type UsageShown, type UsageState } from "./usage-state.ts";
import { MobileSettingsRoot, SettingsBreadcrumb, SettingsNavigation, SettingsShell, SettingsSection, SettingsHost, SettingsFailure, SettingsLoading } from "./settings-shell-view.tsx";
import { MOBILE } from "../ui/platform.ts";
import type { PanePage } from "../bar/pane.ts";

import { A, type App, appsIn, appsOut, type AppsView, loadApps, type McpServer, renderAppPermissions, renderApps, renderCloudflare, renderMcpServer, renderRayfish, renderTailscale, startConnect, startServerAdd, THIS_MAC } from "./apps.ts";
import { toWindow } from "../chat/chat.ts";
import { openSession } from "../chat/history.ts";
import { refreshChatModels, syncModelChoices, syncOwnerModels, syncProviderAuth, syncServerKeys } from "../chat/model.ts";
import { bar, type LinkState, S, windowHooks } from "../bar/core.ts";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { hintModel } from "../bar/hints.ts";
import { renderInvitePhone } from "../bar/link.ts";
import { rayfishOffered } from "./rayfish-state.ts";
import { tailscaleOffered } from "./tailscale-state.ts";
import { CLOUDFLARE_SUB, RAYFISH_SUB, TAILSCALE_SUB, back, fitPath, isPage, openSub, pageLabel, recallPath, rememberPath, samePath, selectPage, type SettingsPage, type SettingsPath, type SettingsPlace, type SettingsSub } from "./settings-nav.ts";
import { show } from "../bar/views.ts";
import { type Reach } from "./server-state.ts";

import { invoke, IS_TAURI, listen } from "../ui/tauri.ts";
import { toggleShortcuts } from "../ui/shortcutsheet.tsx";
import { latest, STALE } from "../ui/active.ts";

/// How long a pause in live mode waits before it sends (PauseLength).
export type PauseLength = "short" | "normal" | "long";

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
  /// How long that pause is. Older apps leave it out.
  pause_length?: PauseLength;
  /// What hears and answers in live mode. Older apps leave it out.
  /// Live mode reads replies aloud; off, they show by the avatar. Older apps leave it out.
  speak_replies?: boolean;
  /// Live mode plays its short sounds. Older apps leave it out.
  voice_sounds?: boolean;
  /// Whether this computer is a Mac the assistant could use.
  mac: boolean;
  /// What the assistant may do on this Mac.
  mac_access: MacAccess;
  /// The privacy shield. Older apps leave it out.
  privacy?: PrivacyShield;
  /// Working in the background. Older apps leave it out.
  background?: BackgroundWork;
  /// Show the assistant on screen.
  show_avatar: boolean;
}
/// What never leaves this Mac: apps kept out of screenshots and screen reads, and whether
/// passwords and secrets are masked.
export interface PrivacyShield {
  on: boolean;
  /// App names or bundle identifiers.
  blocked: string[];
}
/// Whether the assistant works beside the user, leaving them their pointer, keyboard and front window, and whether it
/// may bring an app forward when an action needs that.
export interface BackgroundWork {
  on: boolean;
  bring_forward: boolean;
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
export interface DeviceList {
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
  /// Whether the server answered the last list of devices; null before it did.
  reach: Reach | null;
  path: SettingsPath | null;
  local: { set: MacSettings; linked: boolean } | null;
  /// The assistant's models; null until the server answered, or when it does not say.
  models: OwnerModels | null;
  /// OpenRouter's models the owner may pick, sorted; null until listed, or when the server does not list them.
  modelChoices: ListedModel[] | null;
  /// OpenRouter's decision models the owner may pick, sorted; null until listed.
  decisionChoices: ListedModel[] | null;
  /// Connected status of ChatGPT plan usage and OpenRouter; null until loaded or on older servers.
  providerAuth: ProviderAuthStatus | null;
  /// Configurable server API keys; null until loaded or on older servers.
  serverKeys: ServerKeysStatus | null;
  /// Whose Firecrawl key the user's chats use; null until loaded or on older servers.
  firecrawl: FirecrawlIntegration | null;
  /// What hears the user and what reads aloud; null until loaded or on older servers.
  voiceModels: VoiceModels | null;
  /// The languages the user speaks to Thingy; null until the server answered, or when it has no such setting.
  speaking: SpeakingLanguages | null;
  /// Where dictation is written; null where the phone cannot do it, and on a computer.
  phoneDictation: PhoneDictation | null;
  /// When the user's chats compact on their own; null until the server answered, or when it has no such setting.
  compaction: CompactionSettings | null;
  /// How closely a memory must match before automatic recall includes it; null until the server answered or on older servers.
  recall: RecallSensitivity | null;
  /// The model the user's memories are embedded with; null until the server answered, or when it has no such setting.
  embedding: EmbeddingSettings | null;
  /// Active runtime memory backend settings; null until loaded or on older servers.
  memoryBackend: MemoryBackendSettings | null;
  /// The secrets the assistant's commands may use, without values; null until the server answered, or when it does not keep them.
  secrets: Secret[] | null;
  /// Inbound webhooks and the server's public URL; null until the server answered or on older servers.
  webhooks: WebhooksState | null;
  /// Event listeners; null until the server answered or on older servers.
  listeners: Listener[] | null;
  /// Who is on the server; null until it answered or on older servers.
  people: People | null;
  /// The user's saved instructions; null until the server answered or on older servers.
  instructions: string | null;
  /// What the agents used and changed.
  usage: UsageState;
} = { root: null, token: 0, devices: null, reach: null, path: null, local: null, models: null, modelChoices: null, decisionChoices: null, providerAuth: null, serverKeys: null, firecrawl: null, voiceModels: null, speaking: null, phoneDictation: null, compaction: null, recall: null, embedding: null, memoryBackend: null, secrets: null, webhooks: null, listeners: null, people: null, instructions: null, usage: NEW_USAGE };

/// Draws Settings into `root` (the window's sheet), or the bar when none.
/// The sheet opens on `page` when given, else on the page picked last.
export async function renderSettings(root?: HTMLElement, page?: string | SettingsPlace) {
  // A new sheet starts on `page`, or where the last one was left.
  if (root !== undefined && root !== SET.root) {
    const place = placeAt(page);
    SET.path = place?.path ?? recallPath(store());
    aimAt(place);
    mobileIndex = MOBILE && place === null;
  }
  if (root !== undefined) SET.root = root;
  else if (SET.root && !SET.root.isConnected) SET.root = null;
  // The window shows Settings as its sheet, never as a page of the pane.
  if (!SET.root && windowHooks) return windowHooks.openSettings();
  if (!SET.root) S.view = "settings";
  if (root && shownSheet !== root) showSheet(root, createElement(SettingsLoading));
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
  modelsRead.run(invoke<OwnerModels | null>("owner_models")).then(m => {
    if (m === STALE) return false;
    SET.models = m;
    syncOwnerModels(m);
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      // The section comes or goes with the answer.
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  invoke<OwnerModelChoices | null>("owner_model_choices").then(c => {
    // The server sends them sorted: the suggested ones first, then by name.
    SET.modelChoices = c && c.models;
    SET.decisionChoices = c && (c.decision_models ?? null);
    syncModelChoices(SET.modelChoices, c ? (c.media_prices ?? []) : null, c ? (c.media_models ?? []) : null);
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  invoke<ProviderAuthStatus | null>("provider_auth").then(a => {
    SET.providerAuth = a;
    syncProviderAuth(a);
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  invoke<ServerKeysStatus | null>("server_keys").then(k => {
    SET.serverKeys = k;
    syncServerKeys(k);
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  firecrawlRead.run(invoke<FirecrawlIntegration | null>("firecrawl_integration")).then(info => {
    if (info !== STALE) SET.firecrawl = info;
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  readVoiceModels(alive);
  speakingRead.run(invoke<SpeakingLanguages | null>("speaking_languages")).then(l => {
    if (l !== STALE) SET.speaking = l;
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  if (MOBILE && IS_TAURI) void readPhoneDictation().then(() => { if (alive()) redrawSettings(); });
  compactionRead.run(invoke<CompactionSettings | null>("compaction_settings")).then(c => {
    if (c !== STALE) SET.compaction = c;
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  recallRead.run(invoke<unknown>("recall_sensitivity")).then(r => {
    if (r !== STALE) SET.recall = parseRecallSensitivity(r);
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  readEmbedding(alive);
  memoryBackendRead.run(invoke<unknown>("get_memory_backend")).then(raw => {
    if (raw !== STALE) {
      const parsed = parseBackendSettings(raw);
      SET.memoryBackend = parsed;
      if (parsed !== null) resetMemoriesForBackend(parsed);
    }
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
  secretsRead.run(invoke<Secret[] | null>("list_secrets")).then(list => {
    if (list === STALE) return false;
    SET.secrets = list;
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      // The page comes or goes with the answer.
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  instructionsRead.run(invoke<string | null>("custom_instructions")).then(text => {
    if (text === STALE) return false;
    SET.instructions = text;
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      // The page comes or goes with the answer.
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  webhooksRead.run(invoke<WebhooksState | null>("list_webhooks")).then(state => {
    if (state === STALE) return false;
    SET.webhooks = state;
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  listenersRead.run(invoke<Listener[] | null>("list_listeners")).then(list => {
    if (list === STALE) return false;
    SET.listeners = list;
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  peopleRead.run(invoke<People | null>("list_people")).then(people => {
    if (people === STALE) return false;
    SET.people = people;
    return true;
  }, e => { console.warn(e); return true; })
    .then(current => {
      if (!alive() || !current) return;
      if (SET.root) return drawSheet();
      redrawSettings();
    });
  readUsage(alive);
  invoke<App[]>("list_apps").then(a => { A.apps = a; }, () => { A.apps ??= []; })
    .then(() => {
      if (alive()) redrawSettings();
    });
  invoke<McpServer[] | null>("list_mcp_servers").then(s => { if (s) A.servers = s; }, () => { A.servers ??= []; })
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

/// The sheet's frame, which Settings renders its content in. The window
/// hands it over (sheet.ts), so the bar never loads the window's modules.
export interface SettingsSheetOwner { close(): void; show(sheet: HTMLElement, content: ReactNode): void }
let sheetOwner: SettingsSheetOwner | null = null;
export function connectSettingsSheet(owner: SettingsSheetOwner) { sheetOwner = owner; }

// `shownSheet` is the sheet Settings is drawn in.
let renderedPath: SettingsPath | null = null;
let shownSheet: HTMLElement | null = null;
let mobileIndex = false;
function showSheet(sheet: HTMLElement, content: ReactNode) {
  shownSheet = sheet;
  sheetOwner?.show(sheet, content);
}

function mobileSubtitle(page: SettingsPage): string {
  switch (page) {
    case "devices": {
      if (SET.reach === "unreachable") return "Server unreachable";
      if (!SET.local?.linked) return "Not connected";
      const n = SET.devices?.length ?? 0;
      return n > 0 ? `Connected · ${n} ${n === 1 ? "device" : "devices"}` : "Connected";
    }
    case "models": {
      const providers: string[] = [];
      if (SET.providerAuth?.chatgpt_connected) providers.push("ChatGPT");
      if (SET.providerAuth?.grok_connected) providers.push("Grok");
      if (SET.providerAuth?.openrouter_connected) providers.push("OpenRouter");
      const direct = SET.providerAuth ? directChats(SET.providerAuth) : [];
      providers.push(...DIRECT_CHAT_SERVICES.filter(({ service }) => direct.includes(service)).map(({ name }) => name));
      return providers.length ? providers.join(" · ") : "Providers, API keys & jobs";
    }
    case "instructions":
      return SET.instructions?.trim() ? "Custom prompt active" : "Add personal preferences";
    case "apps": {
      const names = [
        ...(A.apps?.filter(a => a.connected).map(a => a.name) ?? []),
        ...(A.servers?.filter(s => s.connected).map(s => s.name) ?? []),
      ];
      return names.length ? names.slice(0, 3).join(", ") : "Connect apps and MCP";
    }
    case "voice":
      return SET.speaking?.languages.length ? SET.speaking.languages.join(", ") : "Speech & voice notes";
    case "appearance":
      return "Theme & chat display";
    case "secrets": {
      const n = SET.secrets?.length ?? 0;
      return n > 0 ? `${n} stored` : "Stored credentials";
    }
    case "webhooks": {
      const n = SET.webhooks?.webhooks.length ?? 0;
      return n > 0 ? `${n} active` : "Inbound hooks";
    }
    case "listeners": {
      const n = SET.listeners?.filter(listener => listener.enabled).length ?? 0;
      return n > 0 ? `${n} on` : "Outside event streams";
    }
    case "usage":
      return "Activity & logs";
    case "people": {
      const n = SET.people?.members.filter(member => !member.removed).length ?? 0;
      return SET.people?.admin && n > 0 ? `You and ${n} ${n === 1 ? "other" : "others"}` : "Who uses this server";
    }
    case "computer":
      return "Mac access & privacy";
    default:
      return "";
  }
}

function renderShell(sheet: HTMLElement, pages: SettingsPage[], path: SettingsPath, version: string) {
  const openPage = (page: SettingsPage) => {
    const next = selectPage(page);
    if (mobileIndex) {
      mobileIndex = false;
      if (SET.path && samePath(SET.path, next)) return drawChrome();
    }
    goTo(next);
  };
  const close = () => sheetOwner?.close();
  const onMobileBack = MOBILE ? () => { mobileIndex = true; drawChrome(); } : null;
  const mobileRoot = MOBILE && mobileIndex ? createElement(MobileSettingsRoot, {
    pages,
    version,
    connected: Boolean(SET.local?.linked && SET.reach !== "unreachable"),
    pageName: pageLabel,
    subtitle: mobileSubtitle,
    count: navCount,
    openPage,
    onReport: () => windowHooks ? windowHooks.openReport() : toWindow("report"),
    close,
  }) : null;

  showSheet(sheet, createElement(SettingsShell, {
    close,
    mobileRoot,
    hideNav: MOBILE,
    navigation: createElement(SettingsNavigation, { pages, path, version, pageName: pageLabel, count: navCount, openPage }),
    breadcrumb: createElement(SettingsBreadcrumb, { path, page: pageLabel(path.page), sub: path.sub ? subLabel(path.sub) : null, icon: path.sub ? subIcon(path.sub) : null, openPage, onMobileBack }),
    children: settingsSections(SET.local?.linked ?? false, true).find(([page]) => page === path.page)?.[1] ?? null,
  }));
}

/// The sheet closed: its pages stop drawing; its content goes with its frame.
export function settingsClosed() {
  if (!shownSheet) return;
  shownSheet = null;
  renderedPath = null;
  mobileIndex = false;
  aimAt(null);
  leavePage();
}
/// Draws the sheet's current page while keeping its navigation mounted.
function drawSheet() {
  const el = SET.root, local = SET.local;
  if (!el || !local) return;
  const sections = settingsSections(local.linked, true);
  const shown = sections.map(([id]) => id);
  // A page the server has not listed yet waits, with the first page shown meanwhile.
  if (waiting !== null && shown.includes(waiting.page)) { SET.path = waiting; waiting = null; }
  const path = SET.path = fitPath(SET.path ?? recallPath(store()), shown, subExists);
  if (waiting === null) rememberPath(store(), path);
  const changed = shownSheet !== el || !renderedPath || !samePath(renderedPath, path);
  const previousFocus = document.activeElement instanceof HTMLElement && el.contains(document.activeElement) ? document.activeElement : null;
  const focus = focusKey(el);
  if (changed) leavePage();
  renderShell(el, shown, path, local.set.version);
  if (changed) mountPage(path);
  renderedPath = path;
  if (previousFocus?.isConnected) previousFocus.focus({ preventScroll: true });
  else if (focus) refocus(el, focus);
  showAim();
}
function drawChrome() {
  const el = SET.root, path = SET.path, local = SET.local;
  if (!el?.isConnected || !path || !local) return;
  renderShell(el, sheetPages(), path, local.set.version);
  showAim();
}

/// Where a search asked to go. `waiting` is its page until the server lists it. `aim` is what to
/// show on it: rows above it can still fill in, so each change of the page brings it back into
/// view until the user does something.
let waiting: SettingsPath | null = null;
let aim: Pick<SettingsPlace, "rows" | "start"> | null = null;
/// The row last pointed out, so a redraw does not flash it again.
let aimed: Element | null = null;
const aimWatch = new MutationObserver(() => showAim());

function placeAt(page: string | SettingsPlace | undefined): SettingsPlace | null {
  if (typeof page === "object") return page;
  return isPage(page) ? { path: selectPage(page), rows: [], start: null } : null;
}
function aimAt(place: SettingsPlace | null) {
  waiting = place?.path ?? null;
  aim = place;
  aimed = null;
  aimWatch.disconnect();
}
for (const input of ["pointerdown", "wheel", "touchmove", "keydown"]) window.addEventListener(input, () => aimAt(null), { capture: true, passive: true });

/// Whether the page opened to add something.
const startsAdding = () => aim?.start?.kind === "add";

/// A label's own words, without those of a button or tag inside it.
const ownText = (el: Element) => [...el.childNodes].filter(node => node.nodeType === Node.TEXT_NODE).map(node => node.textContent).join("").trim();

/// Scrolls the row a search asked for into view, points it out once and puts focus on its control.
function showAim() {
  const box = SET.root?.querySelector(".dset-page");
  if (!aim || waiting !== null || !box) return;
  // Parts of a page that read their own data draw without Settings.
  aimWatch.observe(box, { childList: true, subtree: true });
  const labels = [...box.querySelectorAll("b, h3, .dsec, button, [aria-label]")];
  const label = aim.rows.map(name => labels.find(el => el.getAttribute("aria-label") === name || ownText(el) === name)).find(el => el !== undefined);
  if (!label) return;

  const found = label.closest<HTMLElement>(".dtoggle, .dappr, .dsecret-row, form, [role=group]") ?? label;
  found.scrollIntoView({ block: "nearest" });
  if (!found.contains(document.activeElement)) {
    const control = label.matches("input, textarea, button") ? label : found.querySelector("input:enabled, textarea:enabled, select:enabled, button:enabled");
    if (control instanceof HTMLElement) control.focus({ preventScroll: true });
  }
  if (aimed === found) return;
  aimed = found;
  found.animate([{ backgroundColor: "var(--selected)" }, { backgroundColor: "transparent" }], { duration: 1600, easing: "ease-in" });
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

/// The open sheet shows `page`: one by name, such as "apps", or a place on one.
export function showSettingsPage(page: string | SettingsPlace) {
  const place = placeAt(page);
  if (!place) return;
  const next = place.path;
  aimAt(place);
  if (mobileIndex) {
    mobileIndex = false;
    if (SET.path && samePath(SET.path, next)) return drawChrome();
  }
  goTo(next);
}

/// Esc in the sheet: from a subpage back to its page, or on mobile back to the
/// root Settings list. False when at the top level of Settings.
export function settingsBack() {
  if (!SET.root?.isConnected || !SET.path) return false;
  const to = back(SET.path);
  if (to) {
    goTo(to);
    return true;
  }
  if (MOBILE && !mobileIndex) {
    mobileIndex = true;
    drawChrome();
    return true;
  }
  return false;
}

/// Stops the pages that draw themselves from drawing into the sheet.
function leavePage() {
  appsWaiting = false;
  appsRead.cancel();
  appsOut();
}

const followApps = (view: AppsView, id: string | null) =>
  follow("apps", view === "rayfish" ? RAYFISH_SUB : view === "tailscale" ? TAILSCALE_SUB : view === "cloudflare" ? CLOUDFLARE_SUB : view === "apps" || !id ? null : { kind: view === "mcp" ? "mcp" : "app", id });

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
  if (!sub) {
    renderApps();
    if (aim?.start?.kind === "add") startServerAdd();
    if (aim?.start?.kind === "connect") void startConnect(aim.start.slug);
    return;
  }
  if (sub.kind === "rayfish") return renderRayfish();
  if (sub.kind === "tailscale") return renderTailscale();
  if (sub.kind === "cloudflare") return renderCloudflare();
  const app = () => sub.id === THIS_MAC?.slug ? THIS_MAC : A.apps?.find(a => a.slug === sub.id && a.connected);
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
  const host = (page: SettingsPage) => createElement(SettingsHost, { key: page, page, loading: page === "apps" && appsWaiting, children: page === "apps" ? appsContent : null });
  const set = SET.local?.set;
  const out: [SettingsPage, ReactElement][] = [["general", sec("general", "General")]];
  if (S.server && set?.mac) out.push(["computer", sec("computer", "Computer")]);
  if (S.server) out.push(["voice", sec("voice", "Voice")]);
  out.push(["appearance", sec("appearance", "Appearance")]);
  const server: [SettingsPage, ReactElement] = ["devices", sec("devices", "Thingy server")];
  if (!linked) return S.server ? [...out, server] : out;
  if (SET.models) out.push(["models", sec("models", "Models")]);
  if (SET.instructions !== null) out.push(["instructions", sec("instructions", "Instructions")]);
  out.push(["apps", sheet ? host("apps") : sec("apps", "Apps")]);
  if (SET.secrets) out.push(["secrets", sec("secrets", "Secrets")]);
  if (SET.webhooks) out.push(["webhooks", sec("webhooks", "Webhooks")]);
  if (SET.listeners) out.push(["listeners", sec("listeners", "Listeners")]);
  out.push(["usage", sec("usage", "Usage")]);
  if (SET.people) out.push(["people", sec("people", "People")]);
  out.push(server);
  return out;
}

/// What a subpage is called in the breadcrumb and the left pane.
function subLabel(sub: SettingsSub) {
  if (sub.kind === "app") return sub.id === THIS_MAC?.slug ? THIS_MAC.name : A.apps?.find(a => a.slug === sub.id)?.name ?? sub.id;
  if (sub.kind === "rayfish") return "Rayfish";
  if (sub.kind === "tailscale") return "Tailscale";
  if (sub.kind === "cloudflare") return "Cloudflare";
  return A.servers?.find(s => s.id === sub.id)?.name ?? "App";
}

/// The logo that stands for that name in the breadcrumb; null until the lists are read.
function subIcon(sub: SettingsSub): ReactElement | null {
  if (sub.kind === "rayfish") return createElement("img", { className: "dalogo", src: "rayfish.png", alt: "" });
  if (sub.kind === "tailscale") return createElement("img", { className: "dalogo", src: "tailscale.svg", alt: "" });
  if (sub.kind === "cloudflare") return createElement("img", { className: "dalogo", src: "cloudflare.svg", alt: "" });

  if (sub.kind === "app") {
    const app = sub.id === THIS_MAC?.slug ? THIS_MAC : A.apps?.find(a => a.slug === sub.id);
    return app ? createElement(AppLogo, { app }) : null;
  }

  const server = A.servers?.find(s => s.id === sub.id);
  return server ? createElement(ServerIcon, { server }) : null;
}

/// Whether a remembered subpage still has something to show. Lists not
/// read yet say yes; the page itself checks once they come.
function subExists(sub: SettingsSub) {
  if (sub.kind === "app") return sub.id === THIS_MAC?.slug || !A.apps || A.apps.some(a => a.slug === sub.id && a.connected);
  if (sub.kind === "rayfish") return !A.apps || rayfishOffered(A.rayfish);
  if (sub.kind === "tailscale") return !A.apps || tailscaleOffered(A.tailscale);
  if (sub.kind === "cloudflare") return true;
  return !A.servers || A.servers.some(s => s.id === sub.id && s.connected);
}

/// A count beside a page in the left pane, such as connected apps.
function navCount(page: SettingsPage) {
  if (page === "apps") {
    return (A.apps?.filter(app => app.connected).length ?? 0) + (A.servers?.filter(server => server.connected).length ?? 0);
  }
  if (page === "webhooks") return SET.webhooks?.webhooks.length ?? 0;
  if (page === "listeners") return SET.listeners?.length ?? 0;
  return 0;
}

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
type LocalView = "general" | "computer" | "voice" | "appearance" | "models" | "instructions" | "devices" | "apps" | "secrets" | "webhooks" | "listeners" | "usage" | "people";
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
      settings: local.set,
      linked: local.linked,
      memoryBackend: SET.memoryBackend,
      today: dateValue(new Date()),
      onMemoryBackendSaved: (next: MemoryBackendSettings | null) => {
        if (next !== null) {
          const prevBackend = SET.memoryBackend?.backend ?? M.backend?.backend ?? null;
          memoryBackendRead.cancel();
          SET.memoryBackend = next;
          resetMemoriesForBackend(next);
          if (next.backend === "honcho") {
            embeddingRead.cancel();
            if (embeddingPoll !== null) {
              clearTimeout(embeddingPoll);
              embeddingPoll = null;
            }
            SET.embedding = null;
          } else if (prevBackend !== "native" || SET.embedding === null) {
            const token = SET.token;
            readEmbedding(() => SET.token === token && setShown());
          }
          redrawSettings();
        }
        if (S.view === "memories") void loadMemories();
      },
      busy: generalPending,
      autostart: (enabled: boolean) => void changeGeneral("autostart", "set_autostart", { enabled }),
      avatar: (enabled: boolean) => void changeGeneral("avatar", "set_show_avatar", { enabled }),
      shortcuts: () => windowHooks ? windowHooks.openShortcuts() : toggleShortcuts(),
      report: () => windowHooks ? windowHooks.openReport() : toWindow("report"),
      recall: SET.recall, recallBusy: recallSaving, recallError,
      pickRecall: (sensitivity: RecallSensitivity) => void changeRecallSensitivity(sensitivity),
    }) : null;
    case "computer": return local ? createElement(ComputerView, {
      settings: local.set, busy: generalPending,
      macAccess: (access: MacAccess) => void changeGeneral("mac", "set_mac_access", { access }),
      background: (background: BackgroundWork) => void changeGeneral("background", "set_background", { background }),
      privacy: (shield: PrivacyShield) => void changeGeneral("privacy", "set_privacy", { shield }),
      macSetup: windowHooks ? windowHooks.openMacAccess : null,
    }) : null;
    case "voice": return local ? createElement(VoiceView, {
      settings: local.set, busy: generalPending, live: S.live,
      voice: (choice: NoticeVoice) => void changeGeneral("voice", "set_notice_voice", { choice }),
      pause: (enabled: boolean) => void changeGeneral("pause", "set_send_on_pause", { enabled }),
      pauseLength: (length: PauseLength) => void changeGeneral("pauseLength", "set_pause_length", { length }),
      speak: (enabled: boolean) => void changeGeneral("speak", "set_speak_replies", { enabled }),
      sounds: (enabled: boolean) => void changeGeneral("sounds", "set_voice_sounds", { enabled }),
      speaking: SET.speaking, speakingError,
      languages: (picked: LanguageCode[]) => void pickLanguages(picked),
      phoneDictation: SET.phoneDictation, phoneDictationSaving, pickPhoneDictation: (language: SpeechLanguage | null) => void pickPhoneDictation(language),
      voiceModels: SET.voiceModels, voiceSaving, pickVoiceModel: (job: VoiceJob, model: string | null, voice: string | null) => void pickVoiceModel(job, model, voice),
    }) : null;
    case "appearance": return createElement(AppearanceView);

    case "devices": return local ? createElement(ServerView, {
      settings: local.set, devices: SET.devices, link: S.link, signedOut: S.signedOut, reach: SET.reach,
      refresh: () => void renderSettings(), invite: () => setAway("invite", renderInvitePhone),
      away: () => { if (SET.root) windowHooks?.settingsAway(null); show(null); },
      change: connectChange(),
      children: SET.serverKeys && (SET.serverKeys.can_change || SET.serverKeys.keys.length > 0)
        ? createElement(ServiceKeys, {
          status: SET.serverKeys, busy: serverKeyBusy, error: serverKeyError?.text ?? null, save: saveServerKey,
          personalFirecrawl: SET.firecrawl?.user_key ?? false,
          providerAuth: SET.providerAuth, providerAuthBusy,
          allowDirectChat: (service: DirectChatService, allowed: boolean) => void changeProviders(service, "set_direct_chat", { service, allowed }),
          allowProviderMedia: (service: ServerServiceKey | null, kind: "image" | "video", allowed: boolean) => void changeProviders(service ?? "open_router", "set_provider_media", { service, kind, allowed }),
        }) : null,
    }) : null;
    case "models": return SET.models ? createElement(ModelsView, {
      models: SET.models, choices: SET.modelChoices, decisionChoices: SET.decisionChoices, busy: modelsBusy, error: modelsError, testing: modelTesting,
      pick: (use: ModelUse, model: string | null) => void pickModel(use, model),
      think: (use: ModelUse, thinking: JobThinking) => void pickThinking(use, thinking),
      test: (use: ModelUse) => void testModel(use),
      compaction: SET.compaction, compactionBusy: compactionSaving, compactionError,
      compact: (settings: CompactionSettings) => void changeCompaction(settings),
      embedding: SET.embedding, embeddingBusy: embeddingSaving, embeddingError,
      pickEmbedding: (model: string | null) => void changeEmbedding("set_embedding_model", { model }),
      retryEmbedding: () => void changeEmbedding("retry_embedding_move", {}),
      providerAuth: SET.providerAuth, providerAuthBusy, providerAuthError,
      connectProvider: (provider: ModelProviderAuth) => void runProviderAuth("connect_provider_auth", provider),
      disconnectProvider: (provider: ModelProviderAuth) => void runProviderAuth("disconnect_provider_auth", provider),
      allowOpenRouterChat: (allowed: boolean) => void changeProviders("open_router", "set_openrouter_chat", { allowed }),
      allowDirectChat: (service: DirectChatService, allowed: boolean) => void changeProviders(service, "set_direct_chat", { service, allowed }),
      allowProviderMedia: (service: ServerServiceKey | null, kind: "image" | "video", allowed: boolean) => void changeProviders(service ?? "open_router", "set_provider_media", { service, kind, allowed }),
      directKeys: directKeys(),
      firecrawl: SET.firecrawl, firecrawlBusy, firecrawlError, setFirecrawl: saveFirecrawl,
    }) : null;
    case "apps": return createElement(AppsOverview, { apps: A.apps, servers: A.servers, open: () => setAway("apps", renderApps) });
    case "secrets": return SET.secrets ? createElement(SecretsView, { startAdding: startsAdding(), secrets: SET.secrets, update: editSecrets }) : null;
    case "instructions": return SET.instructions !== null ? createElement(InstructionsView, { saved: SET.instructions, update: keepInstructions }) : null;
    case "webhooks": return SET.webhooks ? createElement(WebhooksView, { startAdding: startsAdding(), state: SET.webhooks, update: editWebhooks, openCloudflare: () => goTo(openSub(CLOUDFLARE_SUB)) }) : null;
    case "people": return SET.people ? createElement(PeopleView, { people: SET.people, update: showPeople }) : null;
    case "listeners": return SET.listeners ? createElement(ListenersView, { listeners: SET.listeners, update: showListeners }) : null;
    case "usage": return createElement(UsageView, { state: SET.usage, pick: askUsage, openChat: openLoggedChat, older: () => void readOlder() });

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

// A pick of languages shows at once and makes a read before or during it stale. Picks made
// while one is saving are sent after it, the last one only; the server answers with what it saved.
let speakingSaving = false, speakingNext: LanguageCode[] | null = null, speakingError: string | null = null;
const speakingRead = latest();
async function pickLanguages(languages: LanguageCode[]) {
  const shown = SET.speaking;
  if (!shown) return;
  SET.speaking = { ...shown, languages }; speakingError = null; speakingRead.cancel();
  redrawSettings();
  if (speakingSaving) { speakingNext = languages; return; }

  speakingSaving = true;
  let sending: LanguageCode[] | null = languages, saved = shown;
  try {
    while (sending) {
      saved = await invoke<SpeakingLanguages>("set_speaking_languages", { languages: sending });
      sending = speakingNext; speakingNext = null;
    }
    SET.speaking = saved;
  } catch (error) {
    speakingError = String(error); speakingNext = null;
    SET.speaking = saved;
  } finally { speakingSaving = false; redrawSettings(); }
}

let phoneDictationSaving: PhoneDictationSaving = { state: "idle", problem: null };
async function readPhoneDictation() {
  try { SET.phoneDictation = await invoke<PhoneDictation | null>("phone_dictation"); } catch (error) { console.warn(error); }
}

/// Saves where dictation is written; a language the phone lacks downloads first. Another pick
/// meanwhile wins, as a download may wait a long time.
let phoneDictationPick = 0;
async function pickPhoneDictation(language: SpeechLanguage | null) {
  const shown = SET.phoneDictation;
  if (!shown) return;
  const pick = ++phoneDictationPick;
  const show = (saving: PhoneDictationSaving) => { phoneDictationSaving = saving; redrawSettings(); };
  let problem: string | null = null;

  try {
    if (language !== null && shown.languages.some(known => known.language === language && !known.installed)) {
      show({ state: "downloading", language });
      if (!await invoke<boolean>("download_speech_language", { language })) problem = downloadsLater(language);
    }
    if (pick !== phoneDictationPick) return;
    if (problem === null) await invoke("set_phone_dictation", { language });
  } catch (error) { problem = String(error); }

  if (pick !== phoneDictationPick) return;
  await readPhoneDictation();
  show({ state: "idle", problem });
}

// A change shows at once and makes a read before or during it stale; the server answers
// with what it saved, or the settings stay as they were with why it refused.
let compactionSaving = false, compactionError: string | null = null;
const compactionRead = latest();
async function changeCompaction(settings: CompactionSettings) {
  const shown = SET.compaction;
  if (!shown || compactionSaving) return;
  SET.compaction = settings; compactionError = null; compactionSaving = true; compactionRead.cancel();
  redrawSettings();
  try {
    SET.compaction = await invoke<CompactionSettings>("set_compaction_settings", { settings });
  } catch (error) {
    compactionError = String(error);
    SET.compaction = shown;
  } finally { compactionSaving = false; redrawSettings(); }
}

let recallSaving = false, recallError: string | null = null;
const recallRead = latest();
async function changeRecallSensitivity(sensitivity: RecallSensitivity) {
  const shown = SET.recall;
  if (!shown || recallSaving || shown === sensitivity) return;
  SET.recall = sensitivity; recallError = null; recallSaving = true; recallRead.cancel();
  redrawSettings();
  try {
    const saved = await invoke<unknown>("set_recall_sensitivity", { sensitivity });
    SET.recall = parseRecallSensitivity(saved) ?? sensitivity;
    window.dispatchEvent(new Event(RECALL_SENSITIVITY_EVENT));
  } catch (error) {
    recallError = String(error);
    SET.recall = shown;
  } finally { recallSaving = false; redrawSettings(); }
}

// While memories move to another embedding model, Settings asks the server how far the
// move got every MOVE_POLL_MS until it ends or stops; the list stays greyed out meanwhile.
let embeddingSaving = false, embeddingError: string | null = null;
let embeddingPoll: ReturnType<typeof setTimeout> | null = null;
const embeddingRead = latest();
const memoryBackendRead = latest();
function readEmbedding(alive: () => boolean) {
  embeddingRead.run(invoke<EmbeddingSettings | null>("embedding_settings")).then(e => {
    if (e !== STALE) SET.embedding = e;
  }, e => {
    console.warn(e);
    SET.embedding = null;
  })
    .then(() => {
      if (!alive()) return;
      redrawSettings();
      pollEmbedding(alive);
    });
}

function pollEmbedding(alive: () => boolean) {
  if (embeddingPoll !== null) clearTimeout(embeddingPoll);
  embeddingPoll = null;
  if (!SET.embedding || !pickerLocked(SET.embedding)) return;
  embeddingPoll = setTimeout(() => { embeddingPoll = null; if (alive()) readEmbedding(alive); }, MOVE_POLL_MS);
}

async function changeEmbedding(command: "set_embedding_model" | "retry_embedding_move", args: Record<string, unknown>) {
  if (!SET.embedding || embeddingSaving) return;
  embeddingSaving = true; embeddingError = null; embeddingRead.cancel();
  const token = SET.token;
  redrawSettings();
  try {
    SET.embedding = await invoke<EmbeddingSettings>(command, args);
  } catch (error) {
    embeddingError = String(error);
  } finally {
    embeddingSaving = false;
    redrawSettings();
    pollEmbedding(() => SET.token === token && setShown());
  }
}

// A saved change makes a list of secrets read before or during it stale.
const secretsRead = latest();
function editSecrets(edit: (list: Secret[]) => Secret[]) {
  if (!SET.secrets) return;
  secretsRead.cancel();
  SET.secrets = edit(SET.secrets);
  redrawSettings();
}

const instructionsRead = latest();
function keepInstructions(saved: string) {
  instructionsRead.cancel();
  SET.instructions = saved;
  redrawSettings();
}

const webhooksRead = latest();
function editWebhooks(edit: (state: WebhooksState) => WebhooksState) {
  if (!SET.webhooks) return;
  webhooksRead.cancel();
  SET.webhooks = edit(SET.webhooks);
  redrawSettings();
}

const peopleRead = latest();
function showPeople(people: People) {
  peopleRead.cancel();
  SET.people = people;
  redrawSettings();
}

const listenersRead = latest();
function showListeners(list: Listener[]) {
  if (!SET.listeners) return;
  listenersRead.cancel();
  SET.listeners = list;
  redrawSettings();
}

// Each read of the log drops the older pages asked for before it.
const useRead = latest();
const logRead = latest();
function readUsage(alive: () => boolean) {
  SET.usage = { ...SET.usage, more: false };
  const shown = () => { if (alive()) redrawSettings(); };
  void readUse().then(shown);
  void readPart(logRead, invoke<AgentLogPage | null>("agent_log", { before: null }), log => { SET.usage = { ...SET.usage, log }; }).then(shown);
}

/// Reads the use the page asks for. A server too old to group it still has sums per agent.
async function readUse() {
  const ask = SET.usage.ask, until = ask.zoom?.to ?? null;
  const starts = ask.zoom ? zoomStarts(ask.zoom) : spanStarts(ask.period, Date.now());
  const answer = async (): Promise<UsageShown | null> => {
    const use = await invoke<UsageBreakdown | null>("usage_breakdown", { starts, by: ask.by, agent: ask.agent, model: ask.model, until });
    // Such a server counts on to now, so its totals are not the range's.
    if (use && until !== null && use.until !== until) throw new Error("Update your Thingy server to zoom in.");
    if (use) return { kind: "spans", ask, starts, use };
    const metrics = await invoke<AgentMetrics | null>("agent_metrics");
    return metrics && { kind: "sums", metrics };
  };
  await readPart(useRead, answer(), use => { SET.usage = { ...SET.usage, use, waiting: false }; });
}

/// Keeps what `answer` says, unless a newer read started.
async function readPart<T>(read: ReturnType<typeof latest>, answer: Promise<T | null>, keep: (part: Loaded<T>) => void) {
  try {
    const value = await read.run(answer);
    if (value === STALE) return;
    keep(value === null ? { kind: "old-server" } : { kind: "ready", value });
  } catch (error) { keep({ kind: "failed", error: String(error) }); }
}

function askUsage(ask: UsageAsk) {
  SET.usage = { ...SET.usage, ask, waiting: true };
  redrawSettings();
  void readUse().then(redrawSettings);
}

async function readOlder() {
  const { log, more } = SET.usage;
  if (more || log.kind !== "ready" || log.value.next === null) return;
  SET.usage = { ...SET.usage, more: true };
  redrawSettings();
  try {
    const older = await logRead.run(invoke<AgentLogPage | null>("agent_log", { before: log.value.next }));
    if (older === STALE) return;
    if (older) SET.usage = { ...SET.usage, log: { kind: "ready", value: withOlder(log.value, older) } };
  } catch (error) { console.warn(error); }
  SET.usage = { ...SET.usage, more: false };
  redrawSettings();
}

/// Closes the sheet and opens the chat a log line names.
function openLoggedChat(id: string) {
  if (SET.root && windowHooks) {
    windowHooks.settingsAway(null);
    return windowHooks.openChat(id);
  }
  void openSession(id);
}

// A pick makes a list of models read before or during it stale.
// The pick the server is checking (none when going back to the server's own), and why it refused one.
let modelTesting: ModelTesting | null = null;
let modelsPicking = false, modelsBusy: ModelNote | null = null, modelsError: ModelNote | null = null;
const modelsRead = latest();
async function pickModel(use: ModelUse, model: string | null) {
  if (modelsPicking) return;
  modelsPicking = true;
  modelTesting = null;
  modelsBusy = model === null ? null : { use, text: model }; modelsError = null; modelsRead.cancel();
  redrawSettings();
  try {
    SET.models = await invoke<OwnerModels>("set_owner_model", { kind: use, model });
    syncOwnerModels(SET.models);
  } catch (error) { modelsError = { use, text: String(error) }; }
  finally { modelsPicking = false; modelsBusy = null; redrawSettings(); }
}

/// Picks how long `use` thinks, or goes back to its default.
async function pickThinking(use: ModelUse, thinking: JobThinking) {
  if (modelsPicking) return;
  modelsPicking = true;
  modelsError = null; modelsRead.cancel();
  redrawSettings();
  try {
    SET.models = await invoke<OwnerModels>("set_job_thinking", { kind: use, thinking: thinking === "default" ? null : thinking });
    syncOwnerModels(SET.models);
  } catch (error) { modelsError = { use, text: String(error) }; }
  finally { modelsPicking = false; redrawSettings(); }
}

/// Tries the model `use` runs on with a tiny probe request on the server.
async function testModel(use: ModelUse) {
  const model = SET.models ? settingOf(SET.models, use).model : null;
  if (!model || modelTesting?.state === "running") return;
  modelTesting = { use, state: "running" };
  redrawSettings();
  let test: ModelTest;
  try {
    test = await invoke<ModelTest>("test_owner_model", { model, kind: use });
  } catch (error) { test = { ok: false, first_token_ms: null, total_ms: 0, error: String(error) }; }
  modelTesting = { use, state: "done", test };
  redrawSettings();
}

// A pick makes a read before or during it stale.
let voiceSaving: VoiceSaving = { state: "idle" };
const voiceModelsRead = latest();
function readVoiceModels(alive: () => boolean) {
  voiceModelsRead.run(invoke<VoiceModels | null>("voice_models")).then(models => {
    if (models !== STALE) SET.voiceModels = models;
  }, e => { console.warn(e); })
    .then(() => { if (alive()) redrawSettings(); });
}

async function pickVoiceModel(job: VoiceJob, model: string | null, voice: string | null) {
  if (voiceSaving.state === "saving") return;
  voiceSaving = { state: "saving", job };
  voiceModelsRead.cancel();
  redrawSettings();
  try {
    SET.voiceModels = await invoke<VoiceModels>("set_voice_model", { job, model, voice });
    voiceSaving = { state: "idle" };
  } catch (error) { voiceSaving = { state: "refused", job, error: String(error) }; }
  redrawSettings();
}

let providerAuthBusy: ModelProviderAuth | ServerServiceKey | null = null, providerAuthError: string | null = null;
async function runProviderAuth(command: "connect_provider_auth" | "disconnect_provider_auth", provider: ModelProviderAuth) {
  await changeProviders(provider, command, { provider });
}

/// Runs `command`, which changes what `provider` serves and answers with the new status.
async function changeProviders(
  provider: ModelProviderAuth | ServerServiceKey,
  command: "connect_provider_auth" | "disconnect_provider_auth" | "set_openrouter_chat" | "set_direct_chat" | "set_provider_media",
  args: Record<string, unknown>,
) {
  if (providerAuthBusy !== null) return;
  providerAuthBusy = provider;
  providerAuthError = null;
  redrawSettings();
  try {
    const status = await invoke<ProviderAuthStatus>(command, args, 310_000);
    SET.providerAuth = status;
    syncProviderAuth(status);
  } catch (error) {
    providerAuthError = String(error);
    return;
  } finally {
    providerAuthBusy = null;
    redrawSettings();
  }

  // The providers list their models again, which takes seconds: the switches do not wait.
  await readServedModels();
  refreshChatModels();
  readVoiceModels(setShown);
  window.dispatchEvent(new CustomEvent("thingy:credits-refresh"));
  redrawSettings();
}

// A later change, or a pick, makes a read before or during it stale.
const choicesRead = latest();

/// Reads the models, their choices and the embeddings again, after what serves them changed.
/// Each applies as it answers: one held for the others could overwrite a newer pick.
async function readServedModels() {
  await Promise.all([
    modelsRead.run(invoke<OwnerModels | null>("owner_models")).then(models => {
      if (models === STALE || !models) return;
      SET.models = models;
      syncOwnerModels(models);
    }, e => { console.warn(e); }),
    choicesRead.run(invoke<OwnerModelChoices | null>("owner_model_choices")).then(choices => {
      if (choices === STALE || !choices) return;
      SET.modelChoices = choices.models;
      SET.decisionChoices = choices.decision_models ?? null;
      syncModelChoices(SET.modelChoices, choices.media_prices ?? [], choices.media_models ?? []);
    }, e => { console.warn(e); }),
    embeddingRead.run(invoke<EmbeddingSettings | null>("embedding_settings")).then(embedding => {
      if (embedding !== STALE && embedding) SET.embedding = embedding;
    }, e => { console.warn(e); }),
  ]);
}

let serverKeyBusy: ServerServiceKey | null = null;
let serverKeyError: { service: ServerServiceKey; text: string } | null = null;
async function saveServerKey(service: ServerServiceKey, apiKey: string | null): Promise<boolean> {
  if (serverKeyBusy !== null) return false;
  serverKeyBusy = service;
  serverKeyError = null;
  redrawSettings();
  try {
    SET.serverKeys = await invoke<ServerKeysStatus>("set_server_key", { service, apiKey });
    syncServerKeys(SET.serverKeys);
    const firecrawl = SET.serverKeys.keys.find(key => key.service === "firecrawl");
    if (SET.firecrawl && firecrawl) SET.firecrawl = { ...SET.firecrawl, server_key: firecrawl.configured };
    const [auth] = await Promise.all([
      invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
      readServedModels(),
    ]);
    if (auth) { SET.providerAuth = auth; syncProviderAuth(auth); }
    readVoiceModels(setShown);
    window.dispatchEvent(new CustomEvent("thingy:credits-refresh"));
    return true;
  } catch (error) {
    serverKeyError = { service, text: String(error) };
    return false;
  } finally {
    serverKeyBusy = null;
    redrawSettings();
  }
}

/// The rows of direct chat and media services among the model providers; only the server's
/// owner gets their keys.
function directKeys(): DirectKey[] {
  if (!SET.serverKeys?.can_change) return [];
  const hasDirectChat = Boolean(SET.providerAuth?.direct_chat);
  const hasMediaSwitches = Array.isArray(SET.providerAuth?.images_off) || Array.isArray(SET.providerAuth?.video_off);
  const keys = SET.serverKeys.keys;
  return MODEL_PROVIDER_SERVICES.flatMap(meta => {
    if (meta.chat ? (!hasDirectChat && !hasMediaSwitches) : !hasMediaSwitches) return [];
    const entry = keys.find(key => key.service === meta.service);
    if (!entry) return [];
    return [{
      service: meta.service,
      entry,
      busy: serverKeyBusy === meta.service,
      locked: serverKeyBusy !== null,
      error: serverKeyError?.service === meta.service ? serverKeyError.text : null,
      save: (apiKey: string | null) => saveServerKey(meta.service, apiKey),
    }];
  });
}

let firecrawlBusy = false, firecrawlError: string | null = null;
const firecrawlRead = latest();
/// Saves the user's own Firecrawl key, or removes it with null; whether it did.
async function saveFirecrawl(apiKey: string | null): Promise<boolean> {
  if (firecrawlBusy) return false;
  firecrawlBusy = true;
  firecrawlError = null;
  firecrawlRead.cancel();
  redrawSettings();
  try {
    SET.firecrawl = await invoke<FirecrawlIntegration>("set_firecrawl_integration", { apiKey });
    return true;
  } catch (error) {
    firecrawlError = String(error);
    return false;
  } finally {
    firecrawlBusy = false;
    redrawSettings();
  }
}

// The data attributes that name a Settings control when it has no id.
const FOCUS_KEYS = ["remove", "vn", "pause", "wait", "goto"];

/// What has focus inside `box`, as a selector that finds it again after
/// a redraw; null when focus is elsewhere.
function focusKey(box: HTMLElement) {
  const a = document.activeElement as HTMLElement | null;
  // A button disabled while it waited drops focus to the body; in the
  // sheet that would let Tab reach the page behind.
  if (!a || a === document.body) return box.closest(".cc-set") ? "*" : null;
  if (a === box || !box.contains(a)) return null;
  if (a.id) return `#${CSS.escape(a.id)}`;
  if (a.dataset.modePick) return `[data-mode-pick="${CSS.escape(a.dataset.modePick)}"]`;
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

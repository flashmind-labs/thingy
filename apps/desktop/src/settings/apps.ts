import { createElement, createRef, type ReactElement, type RefObject } from "react";
import { flushSync } from "react-dom";
import { openBarPage } from "../bar/bar-app.tsx";
import { rayfishOffered, type RayfishState } from "./rayfish-state.ts";
import { RayfishPage } from "./rayfish-view.tsx";
import { tailscaleOffered, type TailscaleState } from "./tailscale-state.ts";
import { TailscalePage } from "./tailscale-view.tsx";
import type { CloudflareState } from "./cloudflare-state.ts";
import { CloudflarePage } from "./cloudflare-view.tsx";
import { AppsListView, type Edit } from "./apps-list-view.tsx";
import { AppPermissionsView, MAC } from "./app-permissions-view.tsx";
import { allowedTools, chooseTool, fromPermissions, needsConfirm, stateOf, type AppTools } from "./tool-permissions-state.ts";
import { MOBILE, WINDOWS } from "../ui/platform.ts";
import { McpView } from "./mcp-view.tsx";
import { authDraftOf, checkAuth, checkDraft, checkServerName, emptyDraft, nameAfterCommand, nameAfterUrl, scopeAfterUrl, type AddDraft, type AuthDraft, type FormField, type ProxyDraft } from "./mcp-add-state.ts";
import type { SettingsContentOwner } from "./settings.ts";
import { S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { IS_TAURI, invoke, listen } from "../ui/tauri.ts";

const CAN_LOCAL = IS_TAURI && !MOBILE;

// ---------- Apps ----------

/// An app as `list_apps` sends it.
export interface App {
  slug: string;
  name: string;
  description: string;
  logo_url: string | null;
  connected: boolean;
  /// False when the server lacks what the app needs to connect.
  configured: boolean;
  /// How it signs in: on a page the server hands out, through a
  /// redirect to this Mac, or in-app with phone and code.
  kind: "composio" | "fastmail" | "telegram";
  /// Number of tools this app offers when connected; null/undefined when not connected or from an older server.
  tool_count?: number | null;
}

/// The next step of a Telegram sign-in returned by the server.
export type TelegramAuthStep =
  | { kind: "code"; account_id: string; phone: string }
  | { kind: "password"; account_id: string; hint: string | null }
  | { kind: "connected"; account: AppAccount };

/// In-app Telegram sign-in form state.
export interface TelegramLogin {
  stage: "phone" | "code" | "password";
  add: boolean;
  accountId: string | null;
  phone: string;
  code: string;
  password: string;
  hint: string | null;
  busy: boolean;
  error: string;
}

const emptyTelegramLogin = (add: boolean): TelegramLogin => ({
  stage: "phone",
  add,
  accountId: null,
  phone: "",
  code: "",
  password: "",
  hint: null,
  busy: false,
  error: "",
});

/// One account of an app that connects several, such as Fastmail.
export interface AppAccount {
  id: string;
  /// Its email address, once the server has read it.
  address: string | null;
}

/// Whether Composio Platform is configured for this account (never carries the key).
export interface ComposioIntegration {
  configured: boolean;
  user_key: boolean;
  last4: string | null;
}

/// One 1Password vault the user's Service Account can read.
export interface OnePasswordVault {
  id: string;
  name: string;
}

/// One secret exposed from 1Password, with the hosts it may go to.
export interface OnePasswordSecretSummary {
  name: string;
  hosts: string[];
}

/// The user's 1Password Service Account integration (never carries the token).
export interface OnePasswordState {
  unavailable: string | null;
  connected: boolean;
  last4: string | null;
  vaults: OnePasswordVault[];
  secret_count: number;
  secrets: OnePasswordSecretSummary[];
  warnings: string[];
  error: string | null;
}

/// Whether the assistant's browser on the server runs over CDP on Kitesurf instead of local Chrome.
export interface KitesurfState {
  unavailable: string | null;
  can_change: boolean;
  enabled: boolean;
}

/// A remote MCP server the user added.
export interface McpServer {
  id: string;
  name: string;
  url: string;
  connected: boolean;
  /// Whether it signs in with OAuth.
  sign_in: boolean;
  tools: string[];
  /// The icon of the server's site; null when it has none or the server is too old to send it.
  icon_url: string | null;
  /// How Thingy reaches it, without any secret; null from a server too old to say.
  transport: McpTransportInfo | null;
  /// A stdio server's process; null for an HTTP server or from an older server.
  process: McpProcess | null;
}

/// How an HTTP server signs in, as the server lists it: the method and its names, no secret.
export type McpAuthInfo =
  | { kind: "none" } | { kind: "oauth" } | { kind: "bearer" }
  | { kind: "headers"; names: string[] }
  | { kind: "basic"; user: string }
  | { kind: "unknown" };

/// How Thingy reaches an added server, as the server lists it.
export type McpTransportInfo =
  | { kind: "http"; auth: McpAuthInfo; proxy?: string | null; rayfish?: boolean; tailscale?: boolean }
  | { kind: "stdio"; command: string; args: string[]; env: string[]; place: "mac" | "server" | "unknown"; secrets?: string[]; hosted: McpHosted | null; computer: McpComputer | null }
  | { kind: "unknown" };

/// The user's computer a server runs on, and no other.
export interface McpComputer { id: string; name: string }

/// Where a server Thingy wrote runs: its folder and its Linux user.
export interface McpHosted { folder: string; user: string }

/// A stdio server's process. It starts on first use and stops when idle.
export type McpProcess = { kind: "stopped" } | { kind: "running" } | { kind: "failed"; reason: string } | { kind: "unknown" };

/// A server's tools being read again, or why that failed, shown on its row and in its header.
export type McpRefresh = { kind: "busy" } | { kind: "failed"; message: string };

/// Every tool a server lists. Every usable tool is on until the user turns it off.
export interface McpTools {
  tools: { name: string; description: string; enabled: boolean; usable: boolean }[];
}

export type Level = "ask" | "allow" | "read";

/// What Thingy may do in one app.
export interface AppPermissions {
  level: Level;
  actions: { tool: string; label: string; allowed: boolean }[];
}

/// The user's Mac, opened from Apps like an app. Not on Windows.
export const THIS_MAC: App | null = WINDOWS || MOBILE ? null : { slug: MAC, name: "This Mac", description: "Clicks, types and opens apps for you", logo_url: null, connected: true, configured: true, kind: "composio" };

/// Every tool of `slug`, or from a server too old to list them, its actions
/// as `app_permissions` gives them.
async function readTools(slug: string): Promise<AppTools> {
  let tools: AppTools | null = null, failure: unknown = null;
  try { tools = await invoke<AppTools | null>("app_tools", { slug }); }
  catch (error) { failure = error; }
  if (tools) return tools;
  if (slug === MAC) throw failure ?? new Error("This Mac's tools did not load");
  return fromPermissions(await invoke<AppPermissions>("app_permissions", { slug }));
}

/// A Connect that failed, by app slug.
export interface ConnectError {
  slug: string;
  message: string;
}

interface AppsState {
  apps: App[] | null;
  error: string;
  /// The app whose sign-in is open, and the timer that looks for it.
  connecting: string | null;
  /// Why the last Connect failed, shown on that app's row until the next try.
  connectError: ConnectError | null;
  poll: ReturnType<typeof setInterval> | null;
  /// The app whose permissions are open, its tools once read, and the tool
  /// that sends or deletes waiting on a confirm before it runs without asking.
  open: App | null;
  perms: AppTools | null;
  confirmTool: string | null;
  /// MCP servers added by URL: null until listed, the add form, and the one
  /// whose sign-in is open in the browser.
  servers: McpServer[] | null;
  adding: boolean;
  /// What is typed into the add form, secrets included; cleared once the form closes.
  draft: AddDraft;
  /// The field the last add failed on, and why.
  addError: { field: FormField | "form"; message: string } | null;
  waiting: string | null;
  /// A server id, "new" or `account:<id>` while that is busy.
  busy: string | null;
  /// Servers whose tools are being read again, or failed to be, by id.
  refresh: Map<string, McpRefresh>;
  /// The server whose tools are open, its tools once listed, and whether
  /// Remove waits for a second click.
  server: McpServer | null;
  tools: McpTools | null;
  /// What each of the open server's tools does, when the server says.
  serverPerms: AppTools | null;
  unadd: boolean;
  /// The open server's Change sign-in fields while they are open, and why the change failed.
  authEdit: AuthDraft | null;
  authError: { field: FormField | "form"; message: string } | null;
  /// The open server's Rename field while it is open, and why the rename failed.
  nameEdit: string | null;
  nameError: string | null;
  /// Fastmail's accounts by app slug, the agent's default first; missing when
  /// the server is too old to list them.
  accounts: Record<string, AppAccount[]>;
  removing: string | null;
  /// Why the open app's accounts did not load.
  accountsError: string;
  /// Composio Platform integration status, or null when not loaded / unsupported.
  /// The user's Rayfish networks; null when not loaded, or from a server too old to have them.
  rayfish: RayfishState | null;
  /// The user's tailnet, likewise.
  tailscale: TailscaleState | null;
  /// How the server is published; null when not loaded, or from a server too old to say.
  cloudflare: CloudflareState | null;
  composio: ComposioIntegration | null;
  composioOpen: boolean;
  composioKey: string;
  composioBusy: boolean;
  composioError: string;
  onepassword: OnePasswordState | null;
  onepasswordOpen: boolean;
  onepasswordToken: string;
  onepasswordBusy: boolean;
  onepasswordError: string;
  kitesurf: KitesurfState | null;
  kitesurfBusy: boolean;
  kitesurfError: string;
  /// Live search across Composio apps under Settings > Apps.
  appQuery: string;
  searchResults: App[] | null;
  searching: boolean;
  searchError: string;
  /// In-app Telegram sign-in form when connecting or adding a Telegram account.
  telegramLogin: TelegramLogin | null;
}

/// The Apps view: every app, the one being connected and the one whose
/// permissions are open.
export const A: AppsState = { apps: null, error: "", connecting: null, connectError: null, poll: null, open: null, perms: null, confirmTool: null,
  servers: null, adding: false, draft: emptyDraft(), addError: null, waiting: null, busy: null, refresh: new Map(),
  server: null, tools: null, serverPerms: null, unadd: false, authEdit: null, authError: null, nameEdit: null, nameError: null,
  accounts: {}, removing: null, accountsError: "",
  rayfish: null, tailscale: null, cloudflare: null, composio: null, composioOpen: false, composioKey: "", composioBusy: false, composioError: "",
  onepassword: null, onepasswordOpen: false, onepasswordToken: "", onepasswordBusy: false, onepasswordError: "",
  kitesurf: null, kitesurfBusy: false, kitesurfError: "",
  appQuery: "", searchResults: null, searching: false, searchError: "",
  telegramLogin: null };

/// Stops waiting for a browser sign-in.
const cancelSignIn = () => invoke("cancel_app_sign_in").catch(() => {});

// ---------- Where Apps draws ----------

/// A page Apps shows, as `S.view` names it.
export type AppsView = "apps" | "appperms" | "mcp" | "rayfish" | "tailscale" | "cloudflare";

/// The window's Settings sheet shows Apps in its right pane: `owner`
/// renders Apps there instead of on the page, `view` is what it shows,
/// and `opened` tells Settings when Apps opens another page (an app or a
/// server, by `id`) so its breadcrumb follows.
interface AppsHost {
  owner: SettingsContentOwner;
  view: AppsView | null;
  opened(view: AppsView, id: string | null): void;
}
let host: AppsHost | null = null;

/// Renders Apps through `owner` from now on, until `appsOut`. The page's
/// own view (`S.view`) is left alone.
export function appsIn(opened: AppsHost["opened"], owner: SettingsContentOwner) {
  host = { owner, view: null, opened };
}
export function appsOut() {
  if (appsRoot?.embedded) disposeApps();
  if (mcpRoot?.embedded) disposeMcp();
  if (permsRoot?.embedded) disposePerms();
  if (rayfishRoot?.embedded) disposeRayfish();
  if (tailscaleRoot?.embedded) disposeTailscale();
  if (cloudflareRoot?.embedded) disposeCloudflare();
  host = null;
}
const hosted = () => host;
/// The add form's fields, so a failed add can put focus back.
const addFields: AddFields = { name: createRef<HTMLInputElement>(), url: createRef<HTMLInputElement>(), line: createRef<HTMLInputElement>() };
/// The add form's inputs that focus moves to.
export interface AddFields { name: RefObject<HTMLInputElement | null>; url: RefObject<HTMLInputElement | null>; line: RefObject<HTMLInputElement | null> }
/// Whether Apps shows `view`, in Settings or on the page.
const viewIs = (view: AppsView) => {
  const at = hosted();
  return at ? at.view === view : S.view === view;
};
/// The introduction shows the list too, outside Settings: it draws from `A` on every change.
const watchers = new Set<() => void>();
export function watchApps(changed: () => void): () => void {
  watchers.add(changed);
  return () => { watchers.delete(changed); };
}
const listShown = () => watchers.size > 0 || viewIs("apps");
function showView(view: AppsView, id: string | null) {
  const at = hosted();
  if (!at) return void (S.view = view);
  at.view = view;
  at.opened(view, id);
}
/// The header arrow back to the list of apps, on a page without that breadcrumb.
const backToApps = () => (hosted() ? null : renderApps);
/// Settings has its own back link and Esc.
const backHint = () => (hosted() ? null : hintModel([["esc", "back"]]));

/// Where one Apps page renders: the Settings sheet's owner, or the bar's
/// page root, which releases it when another page takes the bar.
interface AppMount {
  embedded: boolean;
  render(content: ReactElement): void;
  unmount(): void;
}
let mounts = 0;
function mountView(section: AppsView): AppMount {
  const embedded = hosted();

  if (embedded) {
    // A fresh key per mount, so reopening a page starts it from scratch.
    const key = ++mounts, id = section === "apps" ? "apps-react" : section === "mcp" ? "mcp-react" : section === "rayfish" ? "rayfish-react" : section === "tailscale" ? "tailscale-react" : section === "cloudflare" ? "cloudflare-react" : "app-permissions-react";
    return {
      embedded: true,
      render(content) { embedded.owner.show(createElement("div", { key, id, style: { display: "contents" } }, content)); },
      unmount() { embedded.owner.remove(); },
    };
  }

  const page = openBarPage(() => { disposeApps(); disposeMcp(); disposePerms(); disposeRayfish(); disposeTailscale(); disposeCloudflare(); });
  return {
    embedded: false,
    render(content) { flushSync(() => page.show({ view: "apps", props: { section, hints: backHint(), children: content } })); },
    unmount() { flushSync(() => page.show({ view: "none" })); },
  };
}

let appsRoot: AppMount | null = null;
function disposeApps() {
  const current = appsRoot;
  appsRoot = null;
  current?.unmount();
}
export function renderApps() {
  disposeMcp(); disposePerms(); disposeApps(); disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("apps", null);
  A.open = null;
  A.connectError = null;
  appsRoot = mountView("apps");
  drawApps();
  void loadApps();
}

let appsReadVersion = 0;
export async function loadApps() {
  const version = ++appsReadVersion;

  // The app list asks Composio and takes longest, so nothing else waits to start.
  void readRayfish();
  void readTailscale();
  void readCloudflare();
  void readOnePassword();
  void readKitesurf();
  const composioRead = readComposio(version);
  const serversRead = invoke<McpServer[] | null>("list_mcp_servers").catch(() => A.servers);

  try {
    const apps = await invoke<App[]>("list_apps");
    if (version !== appsReadVersion) return;
    A.apps = apps;
    A.error = "";
  } catch (error) {
    if (version !== appsReadVersion) return;
    A.error = String(error);
  }

  const multiAccount = (A.apps ?? []).filter(app => app.kind === "fastmail" || app.kind === "telegram");
  const [servers, , ...accounts] = await Promise.all([
    serversRead,
    composioRead,
    ...multiAccount.map(app => app.connected ? invoke<AppAccount[] | null>("list_app_accounts", { slug: app.slug }).catch(() => null) : Promise.resolve([])),
  ]);
  if (version !== appsReadVersion) return;
  A.servers = servers;
  multiAccount.forEach((app, index) => { const rows = accounts[index]; if (rows) A.accounts[app.slug] = rows; else delete A.accounts[app.slug]; });
  if (A.waiting && A.servers?.find(server => server.id === A.waiting)?.connected) A.waiting = null;
  if (A.connecting && A.apps?.find(app => app.slug === A.connecting)?.connected) stopConnecting();
  if (listShown()) drawApps();
  if (A.appQuery.trim()) void runAppSearch(A.appQuery);
}

/// Reads the Composio key's state, which shows before the lists arrive. An older read that
/// answers late is dropped, so it cannot undo a key saved since.
async function readComposio(version: number) {
  const composio = await invoke<ComposioIntegration | null>("get_composio_integration").catch(() => null);
  if (!composio || version !== appsReadVersion) return;
  A.composio = composio;
  if (listShown()) drawApps();
}

/// Reads the user's networks apart from the lists, which do not wait for it: a Rayfish that is
/// starting takes a moment to say so.
async function readRayfish() {
  try { A.rayfish = await invoke<RayfishState | null>("get_rayfish") ?? null; } catch { return; }
  if (listShown()) drawApps();
}

async function readTailscale() {
  try { A.tailscale = await invoke<TailscaleState | null>("get_tailscale") ?? null; } catch { return; }
  if (listShown()) drawApps();
}

/// Apart from the lists too: it asks the public address whether it answers.
async function readCloudflare() {
  try { A.cloudflare = await invoke<CloudflareState | null>("get_cloudflare") ?? null; } catch { return; }
  if (listShown()) drawApps();
}

async function readOnePassword() {
  try { A.onepassword = await invoke<OnePasswordState | null>("get_onepassword") ?? null; } catch { return; }
  if (listShown()) drawApps();
}

async function readKitesurf() {
  try { A.kitesurf = await invoke<KitesurfState | null>("get_kitesurf") ?? null; } catch { return; }
  if (listShown()) drawApps();
}

let searchTimer: ReturnType<typeof setTimeout> | null = null;
let searchVersion = 0;

function changeAppQuery(query: string) {
  A.appQuery = query;
  A.searchError = "";
  if (searchTimer !== null) {
    clearTimeout(searchTimer);
    searchTimer = null;
  }
  if (!query.trim()) {
    searchVersion++;
    A.searchResults = null;
    A.searching = false;
    drawApps();
    return;
  }
  A.searching = true;
  drawApps();
  searchTimer = setTimeout(() => {
    searchTimer = null;
    void runAppSearch(query);
  }, 250);
}

async function runAppSearch(query: string) {
  const version = ++searchVersion;
  A.searching = true;
  A.searchError = "";
  if (listShown()) drawApps();
  try {
    const results = await invoke<App[]>("search_apps", { query });
    if (version !== searchVersion) return;
    A.searchResults = results;
    A.searchError = "";
  } catch (error) {
    if (version !== searchVersion) return;
    A.searchError = String(error);
  } finally {
    if (version === searchVersion) {
      A.searching = false;
      if (listShown()) drawApps();
    }
  }
}

async function saveComposioKey() {
  if (A.composioBusy) return;
  const key = A.composioKey.trim();
  if (!key) {
    A.composioError = "Paste your Composio Platform API key.";
    drawApps();
    return;
  }
  A.composioBusy = true;
  A.composioError = "";
  drawApps();
  try {
    const updated = await invoke<ComposioIntegration>("set_composio_integration", { apiKey: key });
    A.composio = updated;
    A.composioKey = "";
    A.composioOpen = false;
    A.composioError = "";
    await loadApps();
  } catch (error) {
    A.composioError = String(error);
  } finally {
    A.composioBusy = false;
    if (listShown()) drawApps();
  }
}

async function removeComposioKey() {
  if (A.composioBusy) return;
  A.composioBusy = true;
  A.composioError = "";
  drawApps();
  try {
    const updated = await invoke<ComposioIntegration>("set_composio_integration", { apiKey: null });
    A.composio = updated;
    A.composioKey = "";
    A.composioOpen = false;
    A.composioError = "";
    A.appQuery = "";
    A.searchResults = null;
    await loadApps();
  } catch (error) {
    A.composioError = String(error);
  } finally {
    A.composioBusy = false;
    if (listShown()) drawApps();
  }
}

async function saveOnePasswordToken() {
  if (A.onepasswordBusy) return;
  const token = A.onepasswordToken.trim();
  if (!token) {
    A.onepasswordError = "Paste your 1Password Service Account token.";
    drawApps();
    return;
  }
  A.onepasswordBusy = true;
  A.onepasswordError = "";
  drawApps();
  try {
    const updated = await invoke<OnePasswordState>("set_onepassword", { token });
    A.onepassword = updated;
    A.onepasswordToken = "";
    A.onepasswordOpen = true;
    A.onepasswordError = "";
  } catch (error) {
    A.onepasswordError = String(error);
  } finally {
    A.onepasswordBusy = false;
    if (listShown()) drawApps();
  }
}

async function removeOnePasswordToken() {
  if (A.onepasswordBusy) return;
  A.onepasswordBusy = true;
  A.onepasswordError = "";
  drawApps();
  try {
    const updated = await invoke<OnePasswordState>("set_onepassword", { token: null });
    A.onepassword = updated;
    A.onepasswordToken = "";
    A.onepasswordOpen = false;
    A.onepasswordError = "";
  } catch (error) {
    A.onepasswordError = String(error);
  } finally {
    A.onepasswordBusy = false;
    if (listShown()) drawApps();
  }
}

async function refreshOnePassword() {
  if (A.onepasswordBusy) return;
  A.onepasswordBusy = true;
  A.onepasswordError = "";
  drawApps();
  try {
    A.onepassword = await invoke<OnePasswordState>("refresh_onepassword");
  } catch (error) {
    A.onepasswordError = String(error);
  } finally {
    A.onepasswordBusy = false;
    if (listShown()) drawApps();
  }
}

async function setKitesurf(enabled: boolean) {
  if (A.kitesurfBusy) return;
  A.kitesurfBusy = true;
  A.kitesurfError = "";
  drawApps();
  try {
    A.kitesurf = await invoke<KitesurfState>("set_kitesurf", { enabled });
  } catch (error) {
    A.kitesurfError = String(error);
  } finally {
    A.kitesurfBusy = false;
    if (listShown()) drawApps();
  }
}

async function loadAccounts(app: App) {
  const accounts = app.connected ? await invoke<AppAccount[]>("list_app_accounts", { slug: app.slug }).catch(() => null) : [];
  if (accounts) A.accounts[app.slug] = accounts;
  else delete A.accounts[app.slug];
}

export function drawApps() {
  for (const changed of watchers) changed();
  const current = appsRoot;
  if (!current || !viewIs("apps")) return;
  current.render(createElement(AppsListView, {
    apps: A.apps, accounts: A.accounts, error: A.error, connecting: A.connecting, connectError: A.connectError, servers: A.servers,
    waiting: A.waiting, busy: A.busy, adding: A.adding, addError: A.addError, draft: A.draft, canLocal: CAN_LOCAL,
    fields: addFields, changeDraft,
    add: () => void addServer(), startAdd: startServerAdd,
    cancelAdd: cancelServerAdd,
    cancelServer: () => { A.waiting = null; drawApps(); },
    connectServer: (id: string) => void serverAction("connect", id), removeServer: (id: string) => void serverAction("remove", id),
    refresh: A.refresh, refreshApp: (slug: string) => void refreshApp(slug), refreshServer: (id: string) => void refreshServer(id), refreshAll: () => void refreshAllServers(),
    openServer: (id: string) => void renderMcpServer(A.servers?.find(server => server.id === id)),
    connectApp: connectAppBySlug,
    openApp: (slug: string) => void renderAppPermissions(slug === MAC ? THIS_MAC ?? undefined : A.apps?.find(app => app.slug === slug) ?? A.searchResults?.find(app => app.slug === slug)),
    mac: THIS_MAC,
    cancelApp: stopAppSignIn,
    rayfish: A.rayfish, openRayfish: renderRayfish, tailscale: A.tailscale, openTailscale: renderTailscale, cloudflare: A.cloudflare, openCloudflare: renderCloudflare,
    composio: A.composio,
    composioOpen: A.composioOpen,
    composioKey: A.composioKey,
    composioBusy: A.composioBusy,
    composioError: A.composioError,
    openComposio: () => { A.composioOpen = true; A.composioKey = ""; A.composioError = ""; drawApps(); },
    cancelComposio: () => { A.composioOpen = false; A.composioKey = ""; A.composioError = ""; drawApps(); },
    changeComposioKey: (value: string) => { A.composioKey = value; if (A.composioError) { A.composioError = ""; drawApps(); } },
    saveComposioKey: () => void saveComposioKey(),
    removeComposioKey: () => void removeComposioKey(),
    onepassword: A.onepassword,
    onepasswordOpen: A.onepasswordOpen,
    onepasswordToken: A.onepasswordToken,
    onepasswordBusy: A.onepasswordBusy,
    onepasswordError: A.onepasswordError,
    openOnePassword: () => { A.onepasswordOpen = true; A.onepasswordToken = ""; A.onepasswordError = ""; drawApps(); },
    cancelOnePassword: () => { A.onepasswordOpen = false; A.onepasswordToken = ""; A.onepasswordError = ""; drawApps(); },
    changeOnePasswordToken: (value: string) => { A.onepasswordToken = value; if (A.onepasswordError) { A.onepasswordError = ""; drawApps(); } },
    saveOnePasswordToken: () => void saveOnePasswordToken(),
    removeOnePasswordToken: () => void removeOnePasswordToken(),
    refreshOnePassword: () => void refreshOnePassword(),
    kitesurf: A.kitesurf,
    kitesurfBusy: A.kitesurfBusy,
    kitesurfError: A.kitesurfError,
    setKitesurf: (enabled: boolean) => void setKitesurf(enabled),
    appQuery: A.appQuery,
    searchResults: A.searchResults,
    searching: A.searching,
    searchError: A.searchError,
    changeAppQuery,
    telegramLogin: A.telegramLogin,
    changeTelegramLogin,
    submitTelegramLogin: () => void submitTelegramLogin(null),
    cancelTelegramLogin,
  }));
}
export function hostOf(url: string) {
  try { return new URL(url).host; } catch { return url; }
}

/// Takes a change to the add form. Typed text only updates the draft, since the inputs keep
/// their own value; a change of choice or rows (`redraw`) draws the form again. The name follows
/// the URL or command line until the user types one.
function changeDraft(edit: Edit<AddDraft>, redraw: boolean) {
  const previous = A.draft, edited = edit(previous);
  const nextScope = scopeAfterUrl(edited, CAN_LOCAL);
  const scoped = nextScope !== edited.scope ? { ...edited, scope: nextScope, proxy: nextScope === "local" && (edited.proxy.kind === "rayfish" || edited.proxy.kind === "tailscale") ? { kind: "none" as const } : edited.proxy } : edited;
  const follows = !scoped.nameTyped && (scoped.via !== previous.via || scoped.url !== previous.url || scoped.line !== previous.line);
  A.draft = follows ? { ...scoped, name: scoped.via === "http" ? nameAfterUrl(scoped, scoped.url) : nameAfterCommand(scoped, scoped.line) } : scoped;
  const field = addFields.name.current;
  if (field && field.value !== A.draft.name) field.value = A.draft.name;
  const clearedError = A.addError !== null && A.addError.field !== "form";
  if (clearedError) A.addError = null;
  if (redraw || A.draft.scope !== previous.scope || clearedError) drawApps();
}

/// The add form's input that shows `field`'s mistake, when it has one of its own.
function addInput(field: FormField | "form"): RefObject<HTMLInputElement | null> {
  return field === "name" ? addFields.name : field === "line" ? addFields.line : field === "url" || field === "proxy" || A.draft.via === "http" ? addFields.url : addFields.line;
}

let addFormVersion = 0;
/// Opens the form that adds an MCP server.
export function startServerAdd() { addFormVersion++; A.adding = true; A.draft = emptyDraft(); A.addError = null; drawApps(); }
export function cancelServerAdd() { addFormVersion++; A.adding = false; A.draft = emptyDraft(); A.addError = null; drawApps(); }
export async function addServer() {
  if (A.busy) return;
  const version = addFormVersion, checked = checkDraft(A.draft);

  if (checked.kind === "invalid") {
    const empty = checked.field === "url" || checked.field === "name" || checked.field === "line" && checked.message === "Command";
    A.addError = empty ? null : { field: checked.field, message: checked.message };
    drawApps();
    return addInput(checked.field).current?.focus();
  }

  A.busy = "new";
  A.addError = null;
  drawApps();

  try {
    const command = CAN_LOCAL && A.draft.scope === "local" ? "add_local_mcp_server" : "add_mcp_server_with";
    const server = await invoke<McpServer>(command, checked.value);
    if (addFormVersion === version) { A.adding = false; A.draft = emptyDraft(); }
    if (waitsForBrowser(server)) A.waiting = server.id;
  } catch (e) {
    if (addFormVersion === version) A.addError = { field: "form", message: String(e) };
  }

  A.busy = null;
  await loadApps();
  if (A.adding && addFormVersion === version) addInput("form").current?.focus();
}

async function serverAction(kind: "connect" | "remove", id: string) {
  if (A.busy) return;
  A.busy = id;
  A.error = "";
  A.refresh.delete(id);
  drawApps();

  try {
    if (kind === "connect") {
      const server = await invoke<McpServer>("connect_mcp_server", { id });
      if (waitsForBrowser(server)) A.waiting = id;
    } else {
      await invoke("remove_mcp_server", { id });
    }
  } catch (e) {
    // A failed sign-in shows on the server's own row, where the user clicked.
    if (kind === "connect") A.refresh.set(id, { kind: "failed", message: String(e) });
    else A.error = String(e);
  }

  A.busy = null;
  loadApps();
}

/// Reads server `id`'s tools again by connecting it again, which keeps its token or sign-in and
/// the user's choices; a server whose sign-in no longer works opens it in the browser.
export async function refreshServer(id: string) {
  if (A.refresh.get(id)?.kind === "busy") return;
  A.refresh.set(id, { kind: "busy" });
  drawRefresh();
  await readToolsAgain(id);
  drawRefresh();
  if (listShown()) await loadApps();
}

/// Key in `A.refresh` for a built-in/Composio app, separate from MCP server ids.
export const appRefreshKey = (slug: string) => `app:${slug}`;

/// Re-fetches app `slug`'s tools, bypassing server caches.
export async function refreshApp(slug: string) {
  const key = appRefreshKey(slug);
  if (A.refresh.get(key)?.kind === "busy") return;
  A.refresh.set(key, { kind: "busy" });
  drawRefresh();
  await readAppToolsAgain(slug);
  drawRefresh();
}

/// Reads every connected app's and server's tools again, one at a time so one host is not asked at once.
export async function refreshAllServers() {
  const appSlugs = (A.apps ?? []).filter(app => app.connected && A.refresh.get(appRefreshKey(app.slug))?.kind !== "busy").map(app => app.slug);
  const serverIds = (A.servers ?? []).filter(server => server.connected && A.refresh.get(server.id)?.kind !== "busy").map(server => server.id);
  if (!appSlugs.length && !serverIds.length) return;
  for (const slug of appSlugs) A.refresh.set(appRefreshKey(slug), { kind: "busy" });
  for (const id of serverIds) A.refresh.set(id, { kind: "busy" });
  drawRefresh();
  for (const slug of appSlugs) { await readAppToolsAgain(slug); drawRefresh(); }
  for (const id of serverIds) { await readToolsAgain(id); drawRefresh(); }
  if (listShown()) await loadApps();
}

async function readAppToolsAgain(slug: string) {
  const key = appRefreshKey(slug);
  try {
    const tools = await invoke<AppTools>("refresh_app_tools", { slug });
    A.refresh.delete(key);
    A.apps = A.apps?.map(item => item.slug === slug ? { ...item, tool_count: tools.tools.length } : item) ?? null;
    if (A.open?.slug === slug) { A.perms = tools; drawPerms(); }
  } catch (error) {
    A.refresh.set(key, { kind: "failed", message: refreshFailure(error) });
  }
}

async function readToolsAgain(id: string) {
  try {
    const server = await invoke<McpServer>("connect_mcp_server", { id });
    A.refresh.delete(id);
    if (waitsForBrowser(server)) { A.waiting = id; return; }
    A.servers = A.servers?.map(item => item.id === id ? { ...server, icon_url: server.icon_url ?? item.icon_url } : item) ?? null;
    if (A.server?.id === id) await reloadServerTools(id);
  } catch (error) {
    A.refresh.set(id, { kind: "failed", message: refreshFailure(error) });
  }
}

/// Whether a server that came back not connected is waiting on a browser sign-in. A stdio
/// server has none: it failed to start, and says why in its process.
const waitsForBrowser = (server: McpServer) => !server.connected && server.transport?.kind !== "stdio";

/// What a server's row and header say when its tools could not be read again.
export function refreshFailure(error: unknown): string {
  return `Tools did not refresh: ${String(error)}`;
}

function drawRefresh() {
  if (listShown()) drawApps();
  if (viewIs("mcp")) drawMcpTools();
}

// An app the assistant connected through this Mac.
listen<string>("app-connected", () => {
  if (listShown()) loadApps();
});

// The link back from a server's sign-in, which Rust already handed on.
listen<string | null>("mcp-signed-in", e => {
  A.waiting = null;
  if (e.payload) A.error = `Sign-in did not finish: ${e.payload}`;
  if (listShown()) loadApps();
  if (viewIs("mcp") && A.server) void signedInHere(A.server.id);
});

/// The open server after a browser sign-in ended: listed again, with its tools.
async function signedInHere(id: string) {
  const servers = await invoke<McpServer[] | null>("list_mcp_servers").catch(() => null);
  if (servers) A.servers = servers;
  if (A.server?.id !== id) return;
  await reloadServerTools(id);
  drawMcpTools();
}

/// Signs in to `app` through the browser, with `add` to add an account to
/// it. The error, unless the user cancelled, is kept on the app's row, where
/// reloading the list does not clear it.
let appConnectionVersion = 0;
async function signIn(app: App, add: boolean, version: number) {
  try {
    await invoke("connect_app", { slug: app.slug, kind: app.kind, add });
    return true;
  } catch (e) {
    if (version === appConnectionVersion && A.connecting === app.slug && String(e) !== "cancelled") A.connectError = { slug: app.slug, message: connectFailure(app, e) };
    return false;
  }
}

/// What the row says when `app` did not connect.
export function connectFailure(app: App, error: unknown): string {
  return `${app.name} did not connect (${String(error)}). Try again in a moment.`;
}

/// Connects app `slug` as its Connect button does, once the list has it.
export async function startConnect(slug: string) {
  if (!A.apps) await loadApps();
  if (viewIs("apps")) await connectApp(A.apps?.find(app => app.slug === slug && !app.connected));
}

export function connectAppBySlug(slug: string) {
  void connectApp(A.apps?.find(app => app.slug === slug) ?? A.searchResults?.find(app => app.slug === slug));
}

/// Gives up on the sign-in that is open, if any.
export function stopAppSignIn() {
  if (A.connecting === null) return;
  void cancelSignIn();
  stopConnecting();
}

export function cancelTelegramLogin() {
  A.telegramLogin = null;
  drawApps();
}

async function connectApp(app: App | undefined) {
  if (!app || A.connecting) return;
  if (app.kind === "telegram") {
    A.telegramLogin = emptyTelegramLogin(false);
    A.connectError = null;
    A.error = "";
    drawApps();
    return;
  }
  const version = ++appConnectionVersion;
  A.connecting = app.slug;
  A.connectError = null;
  A.error = "";
  drawApps();
  const signedIn = await signIn(app, false, version);
  if (version !== appConnectionVersion) return;
  if (!signedIn) return stopConnecting();
  // Fastmail is connected once the call returns. A Composio app finishes on
  // its web page, so look again until it shows up, for ten minutes at most.
  if (app.kind === "fastmail") return stopConnecting();
  const until = Date.now() + 10 * 60e3;
  A.poll = setInterval(() => {
    if (Date.now() > until || !listShown()) return stopConnecting();
    loadApps();
  }, 3000);
}

export function changeTelegramLogin(edit: Edit<TelegramLogin>) {
  if (!A.telegramLogin) return;
  A.telegramLogin = edit(A.telegramLogin);
  if (listShown()) drawApps();
  if (viewIs("appperms")) drawPerms();
}

export async function submitTelegramLogin(owner: typeof permsRoot) {
  const login = A.telegramLogin;
  if (!login || login.busy) return;
  const redraw = () => {
    if (owner && A.open) drawPerms();
    else if (listShown()) drawApps();
  };

  if (login.stage === "phone") {
    const phone = login.phone.trim();
    if (!phone) {
      A.telegramLogin = { ...login, error: "Enter your phone number in international format, e.g. +15550001111." };
      redraw();
      return;
    }
    A.telegramLogin = { ...login, busy: true, error: "" };
    redraw();
    try {
      const step = await invoke<TelegramAuthStep>("start_telegram_auth", { phone, add: login.add });
      if (A.telegramLogin !== null) applyTelegramStep(step, owner);
    } catch (error) {
      if (A.telegramLogin !== null) A.telegramLogin = { ...A.telegramLogin, busy: false, error: String(error) };
      redraw();
    }
    return;
  }

  if (login.stage === "code") {
    const code = login.code.trim();
    if (!code || !login.accountId) {
      A.telegramLogin = { ...login, error: "Enter the login code Telegram sent you." };
      redraw();
      return;
    }
    A.telegramLogin = { ...login, busy: true, error: "" };
    redraw();
    try {
      const step = await invoke<TelegramAuthStep>("submit_telegram_code", { accountId: login.accountId, code });
      if (A.telegramLogin !== null) applyTelegramStep(step, owner);
    } catch (error) {
      if (A.telegramLogin !== null) A.telegramLogin = { ...A.telegramLogin, busy: false, error: String(error) };
      redraw();
    }
    return;
  }

  if (!login.password || !login.accountId) {
    A.telegramLogin = { ...login, error: "Enter your two-factor password." };
    redraw();
    return;
  }
  A.telegramLogin = { ...login, busy: true, error: "" };
  redraw();
  try {
    const step = await invoke<TelegramAuthStep>("submit_telegram_password", { accountId: login.accountId, password: login.password });
    if (A.telegramLogin !== null) applyTelegramStep(step, owner);
  } catch (error) {
    if (A.telegramLogin !== null) A.telegramLogin = { ...A.telegramLogin, busy: false, error: String(error) };
    redraw();
  }
}

function applyTelegramStep(step: TelegramAuthStep, owner: typeof permsRoot) {
  const current = A.telegramLogin;
  if (!current) return;
  if (step.kind === "code") {
    A.telegramLogin = { ...current, stage: "code", accountId: step.account_id, phone: step.phone, code: "", busy: false, error: "" };
  } else if (step.kind === "password") {
    A.telegramLogin = { ...current, stage: "password", accountId: step.account_id, password: "", hint: step.hint, busy: false, error: "" };
  } else {
    A.telegramLogin = null;
    if (owner && A.open && permsOn(A.open, owner)) {
      void loadPageAccounts(A.open, owner);
      void loadApps();
    } else {
      void loadApps();
    }
  }
  if (owner && A.open) drawPerms();
  else if (listShown()) drawApps();
}

function stopConnecting() {
  appConnectionVersion++;
  if (A.poll !== null) clearInterval(A.poll);
  A.poll = null;
  A.connecting = null;
  loadApps();
}

// ---------- An MCP server's tools ----------

/// Opened from a connected server in Apps: its tools, each switched on or
/// off, and Remove.
let mcpRoot: AppMount | null = null;
let mcpBusy = false;
function disposeMcp() {
  const current = mcpRoot;
  mcpRoot = null;
  current?.unmount();
}

let rayfishRoot: AppMount | null = null;
function disposeRayfish() {
  const current = rayfishRoot;
  rayfishRoot = null;
  current?.unmount();
}
/// The user's Rayfish networks, opened from Integrations or a proxy choice.
export function renderRayfish() {
  disposeMcp(); disposePerms(); disposeApps(); disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("rayfish", null);
  rayfishRoot = mountView("rayfish");
  rayfishRoot.render(createElement(RayfishPage, { back: backToApps(), initial: rayfishOffered(A.rayfish) ? A.rayfish : null, changed: (state: RayfishState) => { A.rayfish = state; } }));
}

let tailscaleRoot: AppMount | null = null;
function disposeTailscale() {
  const current = tailscaleRoot;
  tailscaleRoot = null;
  current?.unmount();
}
/// The user's tailnet, opened from Integrations or a proxy choice.
export function renderTailscale() {
  disposeMcp(); disposePerms(); disposeApps(); disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("tailscale", null);
  tailscaleRoot = mountView("tailscale");
  tailscaleRoot.render(createElement(TailscalePage, { back: backToApps(), initial: tailscaleOffered(A.tailscale) ? A.tailscale : null, changed: (state: TailscaleState) => { A.tailscale = state; } }));
}

let cloudflareRoot: AppMount | null = null;
function disposeCloudflare() {
  const current = cloudflareRoot;
  cloudflareRoot = null;
  current?.unmount();
}
/// The server's address on Cloudflare, opened from Integrations or Webhooks.
export function renderCloudflare() {
  disposeMcp(); disposePerms(); disposeApps(); disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("cloudflare", null);
  cloudflareRoot = mountView("cloudflare");
  cloudflareRoot.render(createElement(CloudflarePage, { back: backToApps(), initial: A.cloudflare, changed: (state: CloudflareState | null) => { A.cloudflare = state; } }));
}

export async function renderMcpServer(server: McpServer | undefined) {
  if (!server) return;
  disposeMcp();
  disposePerms();
  disposeApps();
  disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("mcp", server.id);
  Object.assign(A, { server, tools: null, serverPerms: null, confirmTool: null, unadd: false, authEdit: null, authError: null, nameEdit: null, nameError: null, error: "" });
  mcpBusy = false;
  mcpRoot = mountView("mcp");
  const owner = mcpRoot;
  drawMcpTools();
  try {
    const [tools, perms] = await Promise.all([invoke<McpTools>("list_mcp_tools", { id: server.id }), invoke<AppTools>("app_tools", { slug: server.id }).catch(() => null)]);
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) { A.tools = tools; A.serverPerms = perms; }
  } catch (error) {
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) A.error = String(error);
  }
  if (mcpRoot === owner && viewIs("mcp") && A.server === server) drawMcpTools();
}
/// Lists the open server's tools again after they were refreshed.
async function reloadServerTools(id: string) {
  const owner = mcpRoot, listed = A.servers?.find(server => server.id === id) ?? A.server;
  try {
    const [tools, perms] = await Promise.all([invoke<McpTools>("list_mcp_tools", { id }), invoke<AppTools>("app_tools", { slug: id }).catch(() => null)]);
    if (mcpRoot === owner && viewIs("mcp") && A.server?.id === id) Object.assign(A, { server: listed, tools, serverPerms: perms, confirmTool: null, error: "" });
  } catch (error) {
    if (mcpRoot === owner && viewIs("mcp") && A.server?.id === id) A.error = String(error);
  }
}
export function drawMcpTools() {
  const server = A.server, current = mcpRoot;
  if (!server || !current || !viewIs("mcp")) return;
  const toggle = (name: string) => {
    const tools = A.tools, tool = tools?.tools.find(item => item.name === name);
    if (!tools || !tool || mcpBusy) return;
    void setTool(name, !tool.enabled);
  };
  const pick = (name: string, state: "allow" | "ask") => {
    const perms = A.serverPerms, tool = perms?.tools.find(item => item.tool === name);
    if (!perms || !tool || mcpBusy || stateOf(perms, tool) === state) return;
    if (needsConfirm(perms, tool, state)) { A.confirmTool = name; drawMcpTools(); return; }
    void saveServerTools(server, chooseTool(perms, name, state));
  };
  const actions = { confirming: A.confirmTool, saving: mcpBusy, choose: pick,
    confirm: () => { const perms = A.serverPerms; if (perms && A.confirmTool) void saveServerTools(server, chooseTool(perms, A.confirmTool, "allow")); },
    cancel: () => { A.confirmTool = null; drawMcpTools(); } };
  current.render(createElement(McpView, { back: backToApps(), server, tools: A.tools, perms: A.serverPerms, actions, error: A.error, confirming: A.unadd, busy: mcpBusy, toggle,
    refresh: A.refresh.get(server.id) ?? null, refreshTools: () => void refreshServer(server.id),
    waiting: A.waiting === server.id, authEdit: A.authEdit, authError: A.authError,
    rayfish: A.rayfish, openRayfish: renderRayfish, tailscale: A.tailscale, openTailscale: renderTailscale, saveProxy: (proxy: ProxyDraft) => changeServer(server, () => proxy.kind === "rayfish" || proxy.kind === "tailscale"
      ? invoke<McpServer>(`use_${proxy.kind}_for_mcp`, { id: server.id })
      : invoke<McpServer>("set_mcp_proxy", { id: server.id, proxy: proxy.kind === "custom" ? proxy.url : null })),
    saveComputer: (computer: string) => changeServer(server, () => invoke<McpServer>("set_mcp_computer", { id: server.id, computer })),
    startAuth: () => { if (server.transport?.kind === "http") { A.authEdit = authDraftOf(server.transport.auth); A.authError = null; drawMcpTools(); } },
    changeAuth: (edit: Edit<AuthDraft>, redraw: boolean) => { if (!A.authEdit) return; A.authEdit = edit(A.authEdit); if (A.authError) { A.authError = null; drawMcpTools(); } else if (redraw) drawMcpTools(); },
    cancelAuth: () => { A.authEdit = null; A.authError = null; drawMcpTools(); },
    saveAuth: () => void saveAuth(server),
    nameEdit: A.nameEdit, nameError: A.nameError,
    startRename: () => { A.nameEdit = server.name; A.nameError = null; drawMcpTools(); },
    changeName: (name: string) => { if (A.nameEdit === null) return; A.nameEdit = name; if (A.nameError) { A.nameError = null; drawMcpTools(); } },
    cancelRename: () => { A.nameEdit = null; A.nameError = null; drawMcpTools(); },
    saveName: () => void saveName(server),
    confirmRemove: () => { A.unadd = true; drawMcpTools(); },
    cancelRemove: () => { A.unadd = false; drawMcpTools(); },
    remove: () => void removeServer(server),
  }));
}
/// Changes how the open server is reached, then shows it as it connected; false when it failed.
async function changeServer(server: McpServer, change: () => Promise<McpServer>): Promise<boolean> {
  if (mcpBusy) return false;
  const owner = mcpRoot, here = () => mcpRoot === owner && viewIs("mcp") && A.server?.id === server.id;
  mcpBusy = true; A.error = ""; drawMcpTools();
  try {
    const changed = await change();
    A.servers = A.servers?.map(item => item.id === server.id ? changed : item) ?? null;
    if (here()) {
      A.server = changed;
      await reloadServerTools(server.id);
    }
    return true;
  } catch (error) {
    if (here()) A.error = String(error);
    return false;
  } finally {
    if (here()) { mcpBusy = false; drawMcpTools(); }
  }
}

/// Sends the Change sign-in fields, then shows the server as it connected, or waits for its
/// browser sign-in as reconnecting does.
async function saveAuth(server: McpServer) {
  const draft = A.authEdit;
  if (!draft || mcpBusy) return;
  const checked = checkAuth(draft);
  if (checked.kind === "invalid") { A.authError = { field: checked.field, message: checked.message }; drawMcpTools(); return; }

  const owner = mcpRoot, here = () => mcpRoot === owner && viewIs("mcp") && A.server?.id === server.id;
  mcpBusy = true; A.authError = null; drawMcpTools();

  try {
    const changed = await invoke<McpServer>("set_mcp_auth", { id: server.id, auth: checked.value });
    A.servers = A.servers?.map(item => item.id === server.id ? { ...changed, icon_url: changed.icon_url ?? item.icon_url } : item) ?? null;
    if (here()) {
      A.authEdit = null;
      if (changed.connected) await reloadServerTools(server.id);
      else { if (waitsForBrowser(changed)) A.waiting = server.id; A.server = { ...changed, icon_url: changed.icon_url ?? server.icon_url }; }
    }
  } catch (error) {
    if (here()) A.authError = { field: "form", message: String(error) };
  }

  if (here()) { mcpBusy = false; drawMcpTools(); }
}
/// Sends the Rename field; the server keeps its id, tools and permissions.
async function saveName(server: McpServer) {
  const typed = A.nameEdit;
  if (typed === null || mcpBusy) return;
  const checked = checkServerName(typed, server.name);
  if (checked === null) { A.nameEdit = null; A.nameError = null; drawMcpTools(); return; }
  if (checked.kind === "invalid") { A.nameError = checked.message; drawMcpTools(); return; }

  const owner = mcpRoot, here = () => mcpRoot === owner && viewIs("mcp") && A.server?.id === server.id;
  mcpBusy = true; A.nameError = null; drawMcpTools();

  try {
    const renamed = await invoke<McpServer>("rename_mcp_server", { id: server.id, name: checked.value });
    A.servers = A.servers?.map(item => item.id === server.id ? { ...item, name: renamed.name } : item) ?? null;
    // Renamed in place: the tool loads still under way match the open server by identity.
    if (here() && A.server) { A.server.name = renamed.name; A.nameEdit = null; }
  } catch (error) {
    if (here()) A.nameError = String(error);
  }

  if (here()) { mcpBusy = false; drawMcpTools(); }
}
async function setTool(name: string, enabled: boolean) {
  const server = A.server;
  if (!server || mcpBusy) return;
  const owner = mcpRoot;
  mcpBusy = true; drawMcpTools();
  try {
    const tools = await invoke<McpTools>("set_mcp_tool", { id: server.id, tool: name, enabled });
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) { A.tools = tools; A.error = ""; }
  } catch (error) { if (mcpRoot === owner && viewIs("mcp") && A.server === server) A.error = String(error); }
  if (mcpRoot === owner && viewIs("mcp") && A.server === server) { mcpBusy = false; drawMcpTools(); }
}
async function saveServerTools(server: McpServer, next: AppTools) {
  const previous = A.serverPerms;
  if (!previous || mcpBusy) return;
  const owner = mcpRoot;
  mcpBusy = true; A.confirmTool = null; A.serverPerms = next; drawMcpTools();
  try {
    await invoke("set_app_permissions", { slug: server.id, level: next.level, allowed: allowedTools(next) });
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) A.error = "";
  } catch (error) { if (mcpRoot === owner && viewIs("mcp") && A.server === server) { A.serverPerms = previous; A.error = String(error); } }
  if (mcpRoot === owner && viewIs("mcp") && A.server === server) { mcpBusy = false; drawMcpTools(); }
}
async function removeServer(server: McpServer) {
  if (mcpBusy) return;
  const owner = mcpRoot;
  mcpBusy = true; drawMcpTools();
  try {
    await invoke("remove_mcp_server", { id: server.id });
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) renderApps();
  } catch (error) {
    if (mcpRoot === owner && viewIs("mcp") && A.server === server) { A.error = String(error); mcpBusy = false; drawMcpTools(); }
  }
}

// ---------- An app's permissions ----------

let permsRoot: AppMount | null = null;
let permsBusy = false;
const permsPending = new Set<string>();
const permsVersions = new Map<string, number>();
let accountSignInVersion = 0;
function disposePerms() {
  const current = permsRoot;
  permsRoot = null;
  current?.unmount();
}
const permsOn = (app: App, owner: typeof permsRoot) => !!owner && permsRoot === owner && viewIs("appperms") && A.open === app;
export async function renderAppPermissions(app: App | undefined) {
  if (!app) return;
  disposeMcp(); disposePerms(); disposeApps(); disposeRayfish(); disposeTailscale(); disposeCloudflare();
  showView("appperms", app.slug);
  Object.assign(A, { open: app, perms: null, confirmTool: null, removing: null, error: "", accountsError: "", telegramLogin: null });
  permsBusy = false;
  permsRoot = mountView("appperms");
  const owner = permsRoot, version = permsVersions.get(app.slug) ?? 0;
  drawPerms();
  if (app.kind === "fastmail" || app.kind === "telegram") void loadPageAccounts(app, owner);
  try {
    const tools = await readTools(app.slug);
    if (permsOn(app, owner) && (permsVersions.get(app.slug) ?? 0) === version) A.perms = tools;
  } catch (error) { if (permsOn(app, owner) && (permsVersions.get(app.slug) ?? 0) === version) A.error = String(error); }
  if (permsOn(app, owner)) drawPerms();
}
async function loadPageAccounts(app: App, owner: typeof permsRoot) {
  try {
    const accounts = await invoke<AppAccount[]>("list_app_accounts", { slug: app.slug });
    if (permsOn(app, owner)) { A.accounts[app.slug] = accounts; A.accountsError = ""; }
  } catch (error) { if (permsOn(app, owner)) A.accountsError = String(error); }
  if (permsOn(app, owner)) drawPerms();
}
async function addAccount(app: App, owner: typeof permsRoot) {
  if (app.kind === "telegram") {
    A.telegramLogin = emptyTelegramLogin(true);
    A.error = "";
    drawPerms();
    return;
  }
  if (A.connecting) return;
  const version = ++accountSignInVersion;
  A.connecting = app.slug; A.error = ""; drawPerms();
  try { await invoke("connect_app", { slug: app.slug, kind: app.kind, add: true }); }
  catch (error) { if (version === accountSignInVersion && permsOn(app, owner) && String(error) !== "cancelled") A.error = String(error); }
  if (version !== accountSignInVersion) return;
  A.connecting = null;
  if (permsOn(app, owner)) await loadPageAccounts(app, owner);
  else await loadAccounts(app);
}
async function removeAccount(app: App, id: string, owner: typeof permsRoot) {
  if (A.busy) return;
  A.busy = `account:${id}`; A.removing = null; drawPerms();
  let removed = false;
  try { await invoke("remove_app_account", { slug: app.slug, id }); removed = true; if (permsOn(app, owner)) A.error = ""; }
  catch (error) { if (permsOn(app, owner)) A.error = String(error); }
  A.busy = null;
  if (!permsOn(app, owner)) return;
  await loadPageAccounts(app, owner);
  if (!permsOn(app, owner)) return;
  if (removed && A.accounts[app.slug]?.length === 0) { A.apps = null; renderApps(); }
  else drawPerms();
}
function drawPerms() {
  const app = A.open, owner = permsRoot;
  if (!app || !owner || !permsOn(app, owner)) return;
  owner.render(createElement(AppPermissionsView, {
    back: backToApps(),
    app, tools: A.perms, error: A.error, accountsError: A.accountsError, accounts: A.accounts[app.slug] ?? null,
    connecting: A.connecting === app.slug, busy: A.busy, removing: A.removing, saving: permsBusy || permsPending.has(app.slug),
    retry: () => void renderAppPermissions(app), addAccount: () => void addAccount(app, owner),
    cancelSignIn: () => { accountSignInVersion++; cancelSignIn(); A.connecting = null; drawPerms(); },
    confirmAccount: (id: string) => { A.removing = id; drawPerms(); },
    cancelAccount: () => { A.removing = null; drawPerms(); },
    removeAccount: (id: string) => void removeAccount(app, id, owner),
    disconnect: () => void disconnectApp(app, owner),
    setLevel: (level: Level) => { const tools = A.perms; if (tools && tools.level !== level) void savePermissions(app, owner, { ...tools, level }); },
    confirming: A.confirmTool,
    choose: (name: string, state: "allow" | "ask") => {
      const tools = A.perms, tool = tools?.tools.find(item => item.tool === name);
      if (!tools || !tool || stateOf(tools, tool) === state) return;
      if (needsConfirm(tools, tool, state)) { A.confirmTool = name; drawPerms(); return; }
      void savePermissions(app, owner, chooseTool(tools, name, state));
    },
    confirm: () => { const tools = A.perms; if (tools && A.confirmTool) void savePermissions(app, owner, chooseTool(tools, A.confirmTool, "allow")); },
    cancel: () => { A.confirmTool = null; drawPerms(); },
    telegramLogin: app.kind === "telegram" ? A.telegramLogin : null,
    changeTelegramLogin,
    submitTelegramLogin: () => void submitTelegramLogin(owner),
    cancelTelegramLogin: () => { A.telegramLogin = null; drawPerms(); },
  }));
}
async function disconnectApp(app: App, owner: typeof permsRoot) {
  if (permsBusy || permsPending.has(app.slug)) return;
  permsBusy = true; drawPerms();
  try {
    await invoke("disconnect_app", { slug: app.slug });
    if (permsOn(app, owner)) { A.apps = null; renderApps(); }
  } catch (error) { if (permsOn(app, owner)) { A.error = String(error); permsBusy = false; drawPerms(); } }
}
async function savePermissions(app: App, owner: typeof permsRoot, next: AppTools) {
  const previous = A.perms;
  if (!previous || permsBusy || permsPending.has(app.slug)) return;
  A.confirmTool = null;
  permsPending.add(app.slug);
  permsVersions.set(app.slug, (permsVersions.get(app.slug) ?? 0) + 1);
  A.perms = next; drawPerms();
  let failure: unknown = null;
  try { await invoke("set_app_permissions", { slug: app.slug, level: next.level, allowed: allowedTools(next) }); }
  catch (error) { failure = error; }
  permsVersions.set(app.slug, (permsVersions.get(app.slug) ?? 0) + 1);
  if (permsOn(app, owner)) {
    if (failure) { A.perms = previous; A.error = String(failure); } else A.error = "";
  } else {
    const current = permsRoot, open = A.open;
    if (current && open?.slug === app.slug && permsOn(open, current)) {
      try {
        const tools = await readTools(app.slug);
        if (permsOn(open, current)) { A.perms = tools; A.error = failure ? String(failure) : ""; }
      } catch (error) { if (permsOn(open, current)) { A.perms = null; A.error = String(error); } }
    }
  }
  permsPending.delete(app.slug);
  if (A.open?.slug === app.slug && permsOn(A.open, permsRoot)) drawPerms();
}

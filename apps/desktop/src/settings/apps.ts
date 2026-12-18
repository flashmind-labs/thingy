import { createElement, createRef, type ReactElement } from "react";
import { flushSync } from "react-dom";
import { openBarPage } from "../bar/bar-app.tsx";
import { AppsListView } from "./apps-list-view.tsx";
import { AppPermissionsView, MAC } from "./app-permissions-view.tsx";
import { allowedTools, chooseTool, fromPermissions, needsConfirm, stateOf, type AppTools } from "./tool-permissions-state.ts";
import { WINDOWS } from "../ui/platform.ts";
import { McpView } from "./mcp-view.tsx";
import { nameAfterUrl } from "./mcp-add-state.ts";
import type { SettingsContentOwner } from "./settings.ts";
import { S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { invoke, listen } from "../ui/tauri.ts";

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
  /// How it signs in: on a page the server hands out, or through a
  /// redirect to this Mac.
  kind: "composio" | "fastmail";
}

/// One account of an app that connects several, such as Fastmail.
export interface AppAccount {
  id: string;
  /// Its email address, once the server has read it.
  address: string | null;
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
}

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
export const THIS_MAC: App | null = WINDOWS ? null : { slug: MAC, name: "This Mac", description: "Clicks, types and opens apps for you", logo_url: null, connected: true, configured: true, kind: "composio" };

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
  serverName: string;
  /// Whether the user typed the name, which stops it following the URL.
  nameTyped: boolean;
  serverUrl: string;
  /// The token typed into the add form; cleared once the form closes.
  serverToken: string;
  addError: string;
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
  /// Fastmail's accounts by app slug, the agent's default first; missing when
  /// the server is too old to list them.
  accounts: Record<string, AppAccount[]>;
  removing: string | null;
  /// Why the open app's accounts did not load.
  accountsError: string;
}

/// The Apps view: every app, the one being connected and the one whose
/// permissions are open.
export const A: AppsState = { apps: null, error: "", connecting: null, connectError: null, poll: null, open: null, perms: null, confirmTool: null,
  servers: null, adding: false, serverName: "", nameTyped: false, serverUrl: "", serverToken: "", addError: "", waiting: null, busy: null, refresh: new Map(),
  server: null, tools: null, serverPerms: null, unadd: false,
  accounts: {}, removing: null, accountsError: "" };

/// Stops waiting for a browser sign-in.
const cancelSignIn = () => invoke("cancel_app_sign_in").catch(() => {});

// ---------- Where Apps draws ----------

/// A page Apps shows, as `S.view` names it.
export type AppsView = "apps" | "appperms" | "mcp";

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
  host = null;
}
const hosted = () => host;
/// The add form's fields, so a failed add can put focus back.
const addFields = { name: createRef<HTMLInputElement>(), url: createRef<HTMLInputElement>(), token: createRef<HTMLInputElement>() };
/// Whether Apps shows `view`, in Settings or on the page.
const viewIs = (view: AppsView) => {
  const at = hosted();
  return at ? at.view === view : S.view === view;
};
function showView(view: AppsView, id: string | null) {
  const at = hosted();
  if (!at) return void (S.view = view);
  at.view = view;
  at.opened(view, id);
}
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
    const key = ++mounts, id = section === "apps" ? "apps-react" : section === "mcp" ? "mcp-react" : "app-permissions-react";
    return {
      embedded: true,
      render(content) { embedded.owner.show(createElement("div", { key, id, style: { display: "contents" } }, content)); },
      unmount() { embedded.owner.remove(); },
    };
  }

  const page = openBarPage(() => { disposeApps(); disposeMcp(); disposePerms(); });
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
  disposeMcp(); disposePerms(); disposeApps();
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
  try {
    const apps = await invoke<App[]>("list_apps");
    if (version !== appsReadVersion) return;
    A.apps = apps;
    A.error = "";
  } catch (error) {
    if (version !== appsReadVersion) return;
    A.error = String(error);
  }

  const fastmail = (A.apps ?? []).filter(app => app.kind === "fastmail");
  const [servers, ...accounts] = await Promise.all([
    invoke<McpServer[] | null>("list_mcp_servers").catch(() => A.servers),
    ...fastmail.map(app => app.connected ? invoke<AppAccount[] | null>("list_app_accounts", { slug: app.slug }).catch(() => null) : Promise.resolve([])),
  ]);
  if (version !== appsReadVersion) return;
  A.servers = servers;
  fastmail.forEach((app, index) => { const rows = accounts[index]; if (rows) A.accounts[app.slug] = rows; else delete A.accounts[app.slug]; });
  if (A.waiting && A.servers?.find(server => server.id === A.waiting)?.connected) A.waiting = null;
  if (A.connecting && A.apps?.find(app => app.slug === A.connecting)?.connected) stopConnecting();
  if (viewIs("apps")) drawApps();
}

async function loadAccounts(app: App) {
  const accounts = app.connected ? await invoke<AppAccount[]>("list_app_accounts", { slug: app.slug }).catch(() => null) : [];
  if (accounts) A.accounts[app.slug] = accounts;
  else delete A.accounts[app.slug];
}

export function drawApps() {
  const current = appsRoot;
  if (!current || !viewIs("apps")) return;
  current.render(createElement(AppsListView, {
    apps: A.apps, accounts: A.accounts, error: A.error, connecting: A.connecting, connectError: A.connectError, servers: A.servers,
    waiting: A.waiting, busy: A.busy, adding: A.adding, addError: A.addError, serverName: A.serverName, serverUrl: A.serverUrl, serverToken: A.serverToken,
    fields: addFields, changeName: (value: string) => { A.serverName = value; A.nameTyped = true; }, changeUrl, changeToken: (value: string) => { A.serverToken = value; },
    add: () => void addServer(), startAdd: () => { addFormVersion++; A.adding = true; A.serverName = ""; A.nameTyped = false; A.serverUrl = ""; A.serverToken = ""; A.addError = ""; drawApps(); },
    cancelAdd: cancelServerAdd,
    cancelServer: () => { A.waiting = null; drawApps(); },
    connectServer: (id: string) => void serverAction("connect", id), removeServer: (id: string) => void serverAction("remove", id),
    refresh: A.refresh, refreshServer: (id: string) => void refreshServer(id), refreshAll: () => void refreshAllServers(),
    openServer: (id: string) => void renderMcpServer(A.servers?.find(server => server.id === id)),
    connectApp: (slug: string) => void connectApp(A.apps?.find(app => app.slug === slug)),
    openApp: (slug: string) => void renderAppPermissions(slug === MAC ? THIS_MAC ?? undefined : A.apps?.find(app => app.slug === slug)),
    mac: THIS_MAC,
    cancelApp: () => { cancelSignIn(); stopConnecting(); },
  }));
}
export function hostOf(url: string) {
  try { return new URL(url).host; } catch { return url; }
}

/// Takes the URL typed into the add form, and names the server after it until the user types a name.
function changeUrl(value: string) {
  A.serverUrl = value;
  A.serverName = nameAfterUrl({ name: A.serverName, nameTyped: A.nameTyped }, value);
  const field = addFields.name.current;
  if (field && field.value !== A.serverName) field.value = A.serverName;
}

let addFormVersion = 0;
export function cancelServerAdd() { addFormVersion++; A.adding = false; A.serverToken = ""; A.addError = ""; drawApps(); }
export async function addServer() {
  if (A.busy) return;
  const version = addFormVersion;
  const name = A.serverName.trim(), url = A.serverUrl.trim(), token = A.serverToken.trim() || null;
  if (!name || !url) return (url ? addFields.name : addFields.url).current?.focus();
  A.busy = "new";
  A.addError = "";
  drawApps();

  try {
    const server = await invoke<McpServer>("add_mcp_server", { name, url, token });
    if (addFormVersion === version) { A.adding = false; A.serverName = ""; A.nameTyped = false; A.serverUrl = ""; A.serverToken = ""; }
    if (!server.connected) A.waiting = server.id;
  } catch (e) {
    if (addFormVersion === version) A.addError = String(e);
  }

  A.busy = null;
  await loadApps();
  if (A.adding && addFormVersion === version) addFields.url.current?.focus();
}

async function serverAction(kind: "connect" | "remove", id: string) {
  if (A.busy) return;
  A.busy = id;
  A.error = "";
  drawApps();

  try {
    if (kind === "connect") {
      const server = await invoke<McpServer>("connect_mcp_server", { id });
      if (!server.connected) A.waiting = id;
    } else {
      await invoke("remove_mcp_server", { id });
    }
  } catch (e) {
    A.error = String(e);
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
  if (viewIs("apps")) await loadApps();
}

/// Reads every connected server's tools again, one at a time so one host is not asked at once.
export async function refreshAllServers() {
  const ids = (A.servers ?? []).filter(server => server.connected && A.refresh.get(server.id)?.kind !== "busy").map(server => server.id);
  if (!ids.length) return;
  for (const id of ids) A.refresh.set(id, { kind: "busy" });
  drawRefresh();
  for (const id of ids) { await readToolsAgain(id); drawRefresh(); }
  if (viewIs("apps")) await loadApps();
}

async function readToolsAgain(id: string) {
  try {
    const server = await invoke<McpServer>("connect_mcp_server", { id });
    A.refresh.delete(id);
    if (!server.connected) { A.waiting = id; return; }
    A.servers = A.servers?.map(item => item.id === id ? { ...server, icon_url: server.icon_url ?? item.icon_url } : item) ?? null;
    if (A.server?.id === id) await reloadServerTools(id);
  } catch (error) {
    A.refresh.set(id, { kind: "failed", message: refreshFailure(error) });
  }
}

/// What a server's row and header say when its tools could not be read again.
export function refreshFailure(error: unknown): string {
  return `Tools did not refresh: ${String(error)}`;
}

function drawRefresh() {
  if (viewIs("apps")) drawApps();
  if (viewIs("mcp")) drawMcpTools();
}

// An app the assistant connected through this Mac.
listen<string>("app-connected", () => {
  if (viewIs("apps")) loadApps();
});

// The link back from a server's sign-in, which Rust already handed on.
listen<string | null>("mcp-signed-in", e => {
  A.waiting = null;
  if (e.payload) A.error = `Sign-in did not finish: ${e.payload}`;
  if (viewIs("apps")) loadApps();
});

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

async function connectApp(app: App | undefined) {
  if (!app || A.connecting) return;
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
    if (Date.now() > until || !viewIs("apps")) return stopConnecting();
    loadApps();
  }, 3000);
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
export async function renderMcpServer(server: McpServer | undefined) {
  if (!server) return;
  disposeMcp();
  disposePerms();
  disposeApps();
  showView("mcp", server.id);
  Object.assign(A, { server, tools: null, serverPerms: null, confirmTool: null, unadd: false, error: "" });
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
  current.render(createElement(McpView, { server, tools: A.tools, perms: A.serverPerms, actions, error: A.error, confirming: A.unadd, busy: mcpBusy, toggle,
    refresh: A.refresh.get(server.id) ?? null, refreshTools: () => void refreshServer(server.id),
    confirmRemove: () => { A.unadd = true; drawMcpTools(); },
    cancelRemove: () => { A.unadd = false; drawMcpTools(); },
    remove: () => void removeServer(server),
  }));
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
  disposeMcp(); disposePerms(); disposeApps();
  showView("appperms", app.slug);
  Object.assign(A, { open: app, perms: null, confirmTool: null, removing: null, error: "", accountsError: "" });
  permsBusy = false;
  permsRoot = mountView("appperms");
  const owner = permsRoot, version = permsVersions.get(app.slug) ?? 0;
  drawPerms();
  if (app.kind === "fastmail") void loadPageAccounts(app, owner);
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

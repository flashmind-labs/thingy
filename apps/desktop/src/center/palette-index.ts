// What the palette finds beside the app's own index (palette/index.rs): the
// commands, every setting, and the lists of bots, apps, skills and the rest.
import { S } from "../bar/core.ts";
import type { PaneTarget } from "../bar/pane.ts";
import { cachedBots } from "../lists/bots.ts";
import { cachedDashboards } from "../lists/dashboards.ts";
import { askMemory } from "../lists/memories.ts";
import { askRoutines } from "../lists/routines.ts";
import { askSkill, type Skill } from "../lists/skills.ts";
import { type App, type McpServer, THIS_MAC } from "../settings/apps.ts";
import type { Secret } from "../settings/secrets-state.ts";
import { placeOf, settingsFound } from "../settings/settings-index.ts";
import { openSub, pageLabel, selectPage, type SettingsPage, type SettingsPlace, type SettingsStart, type SettingsSub } from "../settings/settings-nav.ts";
import type { MacSettings } from "../settings/settings.ts";
import type { Listener } from "../settings/listeners-state.ts";
import type { WebhooksState } from "../settings/webhooks-state.ts";
import { MOBILE } from "../ui/platform.ts";
import { setMode } from "../ui/skin.ts";
import { invoke } from "../ui/tauri.ts";
import type { Entry, HitKind, PaletteIndex, Searched } from "./palette-rank.ts";
import { state } from "./state.ts";

/// What the window lends the palette.
export interface PaletteDeps {
  go(target: PaneTarget): unknown;
  settings(place: SettingsPlace): void;
  /// A new chat that starts with this text (⌘↵).
  ask(text: string): void;
  newBot(): void;
  archiveChat(): void;
  newWindow(): void;
  report(): void;
  shortcuts(): void;
  macAccess(): void;
}

/// Something the palette finds, and what picking it does.
export interface Found extends Entry { open(deps: PaletteDeps): void }

/// The lists only the server has. Null before the first answer and from a
/// server that does not keep them. Names only: no secret has its value here.
interface Lists {
  apps: App[] | null;
  servers: McpServer[] | null;
  skills: Skill[] | null;
  secrets: Secret[] | null;
  webhooks: WebhooksState | null;
  mac: boolean;
  /// Pages the server said it does not have.
  missing: ReadonlySet<SettingsPage>;
}
const NONE: Lists = { apps: null, servers: null, skills: null, secrets: null, webhooks: null, mac: false, missing: new Set() };
let lists: Lists = NONE;
/// Counts reads, so an older one that answers late is dropped.
let reads = 0;

/// Reads the lists, calling `changed` as each answers so a slow one holds up none of the rest.
export function readLists(changed: () => void) {
  const read = ++reads;
  const fill = <T,>(command: string, put: (value: T | null) => Partial<Lists>) => {
    invoke<T | null>(command).then(value => {
      if (read !== reads) return;
      lists = { ...lists, ...put(value) };
      changed();
    }, e => console.warn(`reading ${command} for the palette:`, e));
  };
  const page = (name: SettingsPage, there: boolean) => {
    const missing = new Set(lists.missing);
    if (there) missing.delete(name); else missing.add(name);
    return missing;
  };

  fill<MacSettings>("settings", set => ({ mac: set?.mac === true }));
  if (!state.subscribed) { lists = { ...NONE, mac: lists.mac }; return; }
  fill<App[]>("list_apps", apps => ({ apps }));
  fill<McpServer[]>("list_mcp_servers", servers => ({ servers }));
  fill<Skill[]>("list_skills", skills => ({ skills }));
  fill<Secret[]>("list_secrets", secrets => ({ secrets, missing: page("secrets", secrets !== null) }));
  fill<WebhooksState>("list_webhooks", webhooks => ({ webhooks, missing: page("webhooks", webhooks !== null) }));
  fill<Listener[]>("list_listeners", listeners => ({ missing: page("listeners", listeners !== null) }));
}

function found(kind: HitKind, id: string, title: string, detail: string, words: readonly string[], open: Found["open"]): Found {
  return { kind, id, title, detail, updated_at: null, archived: false, keys: [title, ...words].filter(Boolean).map(word => word.toLowerCase()), open };
}

/// The pages listed before anything is typed.
function pages(): Found[] {
  const page = (title: string, target: PaneTarget, words: readonly string[] = []) => found("action", title, title, "", words, deps => { deps.go(target); });
  const settings = page("Settings", "settings", ["preferences"]);
  if (!state.subscribed) return [settings];
  return [
    page("New chat", { chat: { session: null } }, ["start chat"]), page("All chats", "chats", ["chat history"]), page("Profile", "profile", ["about me"]), page("Memories", "memories"),
    page("Routines", "routines", ["schedule"]), page("Skills", "skills"), page("Bots", "bots", ["agents"]), page("Highlights", "highlights", ["marked", "notes"]), page("Apps", "apps", ["connections", "integrations"]), settings,
  ];
}

/// What the palette does rather than opens, found only by typing.
function commands(): Found[] {
  const command = (title: string, words: readonly string[], run: Found["open"]) => found("action", title, title, "", words, run);
  const add = (page: SettingsPage, rows: readonly string[], start: SettingsStart | null) => (deps: PaletteDeps) => deps.settings({ path: selectPage(page), rows, start });
  const everywhere = [
    command("Use the light theme", ["light mode", "switch theme"], () => setMode("light")),
    command("Use the dark theme", ["dark mode", "switch theme"], () => setMode("dark")),
    command("Use the system theme", ["match system", "auto theme", "switch theme"], () => setMode("system")),
    command("Report a problem", ["send feedback", "bug report", "help", "logs"], deps => deps.report()),
    ...MOBILE ? [] : [
      command("New window", ["open window", "split window"], deps => deps.newWindow()),
      command("Keyboard shortcuts", ["keys", "hotkeys", "help"], deps => deps.shortcuts()),
    ],
  ];
  if (!state.subscribed) return everywhere;

  return [
    command("Add app", ["connect app", "new app", "install app", "add integration", "add connection"], add("apps", ["Search apps", "More apps", "Available", "Composio"], null)),
    command("Add MCP server", ["new connection", "add connection", "connect mcp", "custom app", "add server"], add("apps", [], { kind: "add" })),
    command("New bot", ["add bot", "create bot", "new agent", "add agent", "create agent"], deps => deps.newBot()),
    command("New routine", ["add routine", "create routine", "schedule a task", "add reminder"], deps => { askRoutines({ kind: "new" }); deps.go("routines"); }),
    command("Routine grants", ["routine permissions", "revoke grant"], deps => { askRoutines({ kind: "grants" }); deps.go("routines"); }),
    ...lists.missing.has("secrets") ? [] : [command("Add secret", ["new secret", "add a secret", "add token", "add password"], add("secrets", ["Add a secret"], { kind: "add" }))],
    ...lists.missing.has("webhooks") ? [] : [command("Add webhook", ["new webhook", "add a webhook", "create webhook"], add("webhooks", ["Add a webhook"], { kind: "add" }))],
    ...lists.missing.has("listeners") ? [] : [command("Add listener", ["new listener", "add an event listener", "listen to a stream"], add("listeners", ["Add a listener"], { kind: "add" }))],
    ...S.server && !S.signedOut ? [command("Link a device", ["add device", "link phone", "pair phone", "add phone", "qr code"], deps => { deps.go("invite"); })] : [],
    ...S.view === "chat" && S.session !== null ? [command("Archive this chat", ["close chat"], deps => deps.archiveChat())] : [],
    ...lists.mac && S.server && !MOBILE ? [command("Set up Mac access", ["permissions", "accessibility", "screen recording", "full disk access"], deps => deps.macAccess())] : [],
    ...(lists.apps ?? []).filter(app => !app.connected && app.configured).map(app =>
      found("action", `connect:${app.slug}`, `Connect ${app.name}`, "", [app.name, `add ${app.name}`], add("apps", [app.name], { kind: "connect", slug: app.slug }))),
    ...everywhere,
  ];
}

function settings(): Found[] {
  const has = { linked: state.subscribed, server: S.server, live: S.live, mobile: MOBILE, mac: lists.mac, missing: lists.missing };
  return settingsFound(has).map(entry => found("setting", entry.id, entry.title, `Settings · ${pageLabel(entry.path.page)}`, entry.words, deps => deps.settings(entry)));
}

/// Connected apps and every added server.
function apps(): Found[] {
  const open = (sub: SettingsSub) => (deps: PaletteDeps) => deps.settings(placeOf(openSub(sub), []));
  const all = [...(lists.apps ?? []).filter(app => app.connected), ...THIS_MAC && lists.mac ? [THIS_MAC] : []];
  return [
    ...all.map(app => found("app", app.slug, app.name, app.description, ["app permissions"], open({ kind: "app", id: app.slug }))),
    ...(lists.servers ?? []).map(server => found("app", server.id, server.name, server.connected ? "MCP server" : "MCP server, not connected", ["mcp server"],
      server.connected ? open({ kind: "mcp", id: server.id }) : deps => deps.settings(placeOf(selectPage("apps"), [server.name])))),
  ];
}

/// Everything the palette finds now: `index` from the app, and what this window knows.
export function everything(index: PaletteIndex): Searched<Found> {
  const open = (entries: Entry[], run: (entry: Entry, deps: PaletteDeps) => void): Found[] => entries.map(entry => ({ ...entry, open: deps => run(entry, deps) }));
  const on = state.subscribed;
  const row = (page: SettingsPage, name: string) => (deps: PaletteDeps) => deps.settings(placeOf(selectPage(page), [name]));

  return {
    pages: pages(), commands: commands(),
    above: [
      settings(),
      on ? cachedBots().map(bot => found("bot", bot.id, bot.name, bot.description, [bot.description], deps => { deps.go({ chat: { session: null, botId: bot.id } }); })) : [],
      on ? cachedDashboards().map(board => found("dashboard", board.id, board.title, board.description, [board.description], deps => { deps.go({ dashboard: { id: board.id } }); })) : [],
      on ? apps() : [],
    ],
    chats: open(index.chats, openChat),
    below: [
      open(index.memories, (entry, deps) => { askMemory(entry.id); deps.go("memories"); }),
      open(index.routines, (entry, deps) => { askRoutines({ kind: "row", id: entry.id }); deps.go("routines"); }),
      (lists.skills ?? []).map(skill => found("skill", skill.id, skill.name, skill.description, [skill.description], deps => { askSkill(skill.id); deps.go("skills"); })),
      (lists.webhooks?.webhooks ?? []).map(webhook => found("webhook", webhook.id, webhook.name, "Settings · Webhooks", [], row("webhooks", webhook.name))),
      (lists.secrets ?? []).map(secret => found("secret", secret.name, secret.name, "Settings · Secrets", [], row("secrets", secret.name))),
    ],
  };
}

export function openChat(entry: Entry, deps: PaletteDeps) { deps.go({ chat: { session: entry.id } }); }

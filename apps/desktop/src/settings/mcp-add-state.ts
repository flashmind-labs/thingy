import { parse } from "tldts";
import type { McpAuthInfo, McpTransportInfo, McpProcess, McpServer } from "./apps.ts";

/// Labels at the start of a host that name a service, not the site.
const GENERIC = new Set(["www", "mcp", "api"]);
const MAX_NAME = 60;

/// Prefix of every local MCP server saved only on this computer.
export const LOCAL_MCP_PREFIX = "mcp_local--";

/// Whether `id` names a local desktop MCP server rather than one stored on Thingy's server.
export function isLocalMcp(id: string): boolean {
  return id.startsWith(LOCAL_MCP_PREFIX);
}

/// Whether `url` points at this computer's loopback interface (`localhost`, `127.x.x.x`, `[::1]`).
export function isLoopbackUrl(url: string): boolean {
  const host = hostOf(url.trim());
  if (!host) return false;
  return host === "localhost" || host === "[::1]" || host === "::1" || /^127(?:\.\d{1,3}){3}$/.test(host);
}

/// A name for the server at `url`, from its host: `https://notes.example.com/mcp` is "Notes",
/// `https://mcp.example.com` is "Example". Empty for an IP address, localhost or no host.
export function nameFromUrl(url: string): string {
  const host = hostOf(url.trim());
  if (!host || host === "localhost" || host.startsWith("[") || /^[\d.]+$/.test(host)) return "";

  const labels = host.split(".").filter(Boolean);
  const site = labels.length > 1 ? labels.slice(0, -1) : labels;
  while (site.length > 1 && GENERIC.has(site[0] ?? "")) site.shift();

  const first = site[0] ?? "";
  return capitalize(first).slice(0, MAX_NAME);
}

/// The add form's name after the URL changed: derived from the URL until the user types a name.
export function nameAfterUrl(form: { name: string; nameTyped: boolean }, url: string): string {
  return form.nameTyped ? form.name : nameFromUrl(url);
}

/// The add form's name after the command line changed, as `nameAfterUrl` does for a URL.
export function nameAfterCommand(form: { name: string; nameTyped: boolean }, line: string): string {
  return form.nameTyped ? form.name : nameFromCommand(line);
}

function hostOf(url: string): string | null {
  if (!url) return null;
  const withScheme = /^[a-z][a-z\d+.-]*:\/\//i.test(url) ? url : `https://${url}`;
  try { return new URL(withScheme).hostname.toLowerCase() || null; } catch { return null; }
}

const capitalize = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

// ---------- Command lines ----------

/// A command line split into words, or where it could not be.
export type SplitLine = { kind: "words"; words: string[] } | { kind: "unclosed"; quote: "'" | "\"" };

/// Splits `line` as a POSIX shell splits words: spaces separate them, single quotes keep
/// everything, double quotes keep everything but `\"`, `\\`, `\$` and `` \` ``, and a backslash
/// outside quotes keeps the next character. Nothing is expanded: `~` and `$HOME` stay as typed.
export function splitCommandLine(line: string): SplitLine {
  const words: string[] = [];
  let word = "", inWord = false, quote: "'" | "\"" | null = null;

  for (let i = 0; i < line.length; i++) {
    const c = line.charAt(i);

    if (quote === "'") {
      if (c === "'") quote = null;
      else word += c;
    } else if (quote === "\"") {
      if (c === "\"") quote = null;
      else if (c === "\\" && i + 1 < line.length && "\"\\$`".includes(line.charAt(i + 1))) word += line.charAt(++i);
      else word += c;
    } else if (c === "'" || c === "\"") {
      quote = c; inWord = true;
    } else if (c === "\\") {
      if (i + 1 < line.length) word += line.charAt(++i);
      inWord = true;
    } else if (/\s/.test(c)) {
      if (inWord) words.push(word);
      word = ""; inWord = false;
    } else {
      word += c; inWord = true;
    }
  }

  if (quote) return { kind: "unclosed", quote };
  if (inWord) words.push(word);
  return { kind: "words", words };
}

/// `command` and `args` as one line `splitCommandLine` reads back the same.
export function joinCommandLine(command: string, args: readonly string[]): string {
  return [command, ...args].map(quoteWord).join(" ");
}

function quoteWord(word: string): string {
  if (word && /^[\w@%+=:,./~-]+$/.test(word)) return word;
  return `'${word.replace(/'/g, "'\\''")}'`;
}

/// Runners whose first argument that is not a flag names the server.
const RUNNERS = new Set(["npx", "pnpx", "bunx", "uvx", "pipx", "node", "deno", "bun", "python", "python3", "uv", "docker", "pnpm", "yarn", "npm"]);
/// Words a runner takes before the package: `uv run`, `pnpm dlx`, `docker run`.
const RUNNER_VERBS = new Set(["run", "dlx", "exec", "x", "tool"]);

/// A name for a stdio server from its command line: the package it runs, without its scope,
/// version, path or the `mcp-server-` that most carry.
/// `npx -y @modelcontextprotocol/server-filesystem ~/Documents` is "Filesystem".
export function nameFromCommand(line: string): string {
  const split = splitCommandLine(line.trim());
  if (split.kind !== "words") return "";

  const [first, ...rest] = split.words;
  if (!first) return "";

  const runner = RUNNERS.has(baseName(first).toLowerCase());
  const named = runner ? rest.find(word => !word.startsWith("-") && !RUNNER_VERBS.has(word)) ?? "" : first;
  return serverName(named);
}

function serverName(word: string): string {
  const unscoped = word.startsWith("@") ? word.slice(word.indexOf("/") + 1) : word;
  const unversioned = unscoped.replace(/@[^/]*$/, "");
  const base = baseName(unversioned).replace(/\.(m?js|ts|py|exe)$/i, "");
  const bare = base.replace(/^(mcp[-_]server[-_]|server[-_]|mcp[-_])/i, "").replace(/([-_]mcp[-_]server|[-_]mcp|[-_]server)$/i, "");
  return capitalize((bare || base).replace(/[-_]+/g, " ").trim()).slice(0, MAX_NAME);
}

function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? "";
}

// ---------- What the add form sends ----------

/// How an HTTP server signs in, as `McpAuth` sends it.
export type McpAuth =
  | { kind: "none" }
  | { kind: "oauth" }
  | { kind: "bearer"; token: string }
  | { kind: "headers"; headers: McpSecretPair[] }
  | { kind: "basic"; user: string; password: string };

/// A header or an environment variable with its value.
export interface McpSecretPair { name: string; value: string }

/// Where a stdio server runs.
export type McpPlace = "mac" | "server";

/// How Thingy reaches a server it adds, as `add_mcp_server_with` takes it.
export type McpTransport =
  | { kind: "proxied_http"; url: string; auth: McpAuth; proxy: string }
  | { kind: "rayfish_http"; url: string; auth: McpAuth }
  | { kind: "tailscale_http"; url: string; auth: McpAuth }
  | { kind: "http"; url: string; auth: McpAuth }
  | { kind: "stdio"; command: string; args: string[]; env: McpSecretPair[]; place: McpPlace; computer: string | null }
  | { kind: "stdio_with_secrets"; command: string; args: string[]; env: McpSecretPair[]; secrets: string[]; place: McpPlace; computer: string | null };

export type AuthChoice = McpAuth["kind"];

/// The Auth select's choices, in order.
export const AUTH_CHOICES: readonly { choice: AuthChoice; label: string }[] = [
  { choice: "none", label: "None" },
  { choice: "oauth", label: "OAuth sign-in" },
  { choice: "bearer", label: "Bearer token" },
  { choice: "headers", label: "Custom headers" },
  { choice: "basic", label: "Basic (user and password)" },
];

export function parseAuthChoice(value: string): AuthChoice {
  return AUTH_CHOICES.find(item => item.choice === value)?.choice ?? "none";
}

/// One name and value row of a form, with an id that keeps its inputs across redraws.
export interface PairRow { id: number; name: string; value: string }

/// The Auth fields as typed, kept while the user switches between methods.
export interface AuthDraft { choice: AuthChoice; token: string; headers: PairRow[]; user: string; password: string }

/// What an HTTP server is reached through, as picked in a form.
export type ProxyDraft = { kind: "none" } | { kind: "rayfish" } | { kind: "tailscale" } | { kind: "custom"; url: string };

/// How the add form connects.
export type Via = "http" | "stdio";

/// Where the added server's configuration lives: on Thingy's server or only on this computer.
export type McpScope = "remote" | "local";

/// Everything typed into the add form.
export interface AddDraft {
  via: Via;
  scope: McpScope;
  /// Whether the user picked `Remote` or `Local` themselves, stopping URL loopback auto-selection.
  scopeTyped: boolean;
  name: string;
  /// Whether the user typed the name, which stops it following the URL or command.
  nameTyped: boolean;
  url: string;
  proxy: ProxyDraft;
  auth: AuthDraft;
  line: string;
  env: PairRow[];
  /// The names of the saved secrets a command server gets.
  secrets: string[];
  place: McpPlace;
  /// Another of the user's computers it runs on, by id; null for this one.
  computer: string | null;
}

export const emptyAuth = (): AuthDraft => ({ choice: "none", token: "", headers: [], user: "", password: "" });

export const emptyDraft = (): AddDraft => ({ via: "http", scope: "remote", scopeTyped: false, name: "", nameTyped: false, url: "", proxy: { kind: "none" }, auth: emptyAuth(), line: "", env: [], secrets: [], place: "mac", computer: null });

/// Updates `draft` when the user explicitly picks `Remote` or `Local`.
export function chooseScope(draft: AddDraft, scope: McpScope): AddDraft {
  const proxy = scope === "local" && (draft.proxy.kind === "rayfish" || draft.proxy.kind === "tailscale")
    ? { kind: "none" as const }
    : draft.proxy;
  return { ...draft, scope, scopeTyped: true, proxy };
}

/// Automatically selects `Local` for loopback URLs until the user picks `Remote` or `Local`.
export function scopeAfterUrl(draft: AddDraft, canLocal: boolean): McpScope {
  if (!canLocal) return "remote";
  if (draft.scopeTyped || draft.via !== "http") return draft.scope;
  const trimmed = draft.url.trim();
  if (!trimmed) return "remote";
  return isLoopbackUrl(trimmed) ? "local" : "remote";
}

/// The Auth fields for a server that signs in as `info`: the method and its names, with no secret.
export function authDraftOf(info: McpAuthInfo): AuthDraft {
  const draft = emptyAuth();

  switch (info.kind) {
    case "none": case "oauth": case "bearer": return { ...draft, choice: info.kind };
    case "headers": return { ...draft, choice: "headers", headers: info.names.map((name, index) => ({ id: index + 1, name, value: "" })) };
    case "basic": return { ...draft, choice: "basic", user: info.user };
    case "unknown": return draft;
  }
}

/// The proxy choice of a server the user added. A custom proxy's URL may hold a password, so
/// the server sends only a label and the field starts empty.
export function proxyDraftOf(transport: Extract<McpTransportInfo, { kind: "http" }>): ProxyDraft {
  if (transport.rayfish) return { kind: "rayfish" };
  if (transport.tailscale) return { kind: "tailscale" };
  return transport.proxy ? { kind: "custom", url: "" } : { kind: "none" };
}

/// `auth` with the method `choice`; headers start with one empty row.
export function chooseAuth(auth: AuthDraft, choice: AuthChoice): AuthDraft {
  return { ...auth, choice, headers: choice === "headers" && auth.headers.length === 0 ? addRow([]) : auth.headers };
}

export function addRow(rows: readonly PairRow[]): PairRow[] {
  const id = rows.reduce((max, row) => Math.max(max, row.id), 0) + 1;
  return [...rows, { id, name: "", value: "" }];
}

export function removeRow(rows: readonly PairRow[], id: number): PairRow[] {
  return rows.filter(row => row.id !== id);
}

export function editRow(rows: readonly PairRow[], id: number, part: "name" | "value", text: string): PairRow[] {
  return rows.map(row => row.id === id ? { ...row, [part]: text } : row);
}

/// Which field of the form is wrong, and what it says instead of its label.
export type FormField = "url" | "name" | "line" | "token" | "headers" | "user" | "env" | "proxy";
export type Checked<T> = { kind: "ok"; value: T } | { kind: "invalid"; field: FormField; message: string };

const invalid = (field: FormField, message: string): { kind: "invalid"; field: FormField; message: string } => ({ kind: "invalid", field, message });

/// The rows with a name; one with a value and no name is a mistake.
function pairsOf(rows: readonly PairRow[], field: FormField, what: string): Checked<McpSecretPair[]> {
  const pairs: McpSecretPair[] = [];

  for (const row of rows) {
    const name = row.name.trim();
    if (!name && !row.value.trim()) continue;
    if (!name) return invalid(field, `Give each ${what} a name`);
    pairs.push({ name, value: row.value });
  }

  return { kind: "ok", value: pairs };
}

/// What the Auth fields send.
export function checkAuth(auth: AuthDraft): Checked<McpAuth> {
  switch (auth.choice) {
    case "none": case "oauth": return { kind: "ok", value: { kind: auth.choice } };
    case "bearer": return auth.token.trim() ? { kind: "ok", value: { kind: "bearer", token: auth.token.trim() } } : invalid("token", "Paste the token");
    case "headers": {
      const pairs = pairsOf(auth.headers, "headers", "header");
      if (pairs.kind !== "ok") return pairs;
      if (pairs.value.length === 0) return invalid("headers", "Add a header");
      if (pairs.value.some(pair => !pair.value.trim())) return invalid("headers", "Fill in each header's value");
      return { kind: "ok", value: { kind: "headers", headers: pairs.value } };
    }
    case "basic": return auth.user.trim() ? { kind: "ok", value: { kind: "basic", user: auth.user.trim(), password: auth.password } } : invalid("user", "Type the user name");
  }
}

/// The name and transport the add form sends, or the first field to fix.
export function checkDraft(draft: AddDraft): Checked<{ name: string; transport: McpTransport }> {
  const name = draft.name.trim();
  const local = draft.scope === "local";

  if (draft.via === "http") {
    const url = draft.url.trim();
    if (!url) return invalid("url", "Server URL");
    if (!name) return invalid("name", "Name");
    const auth = checkAuth(draft.auth);
    if (auth.kind !== "ok") return auth;
    const proxyKind = local && (draft.proxy.kind === "rayfish" || draft.proxy.kind === "tailscale") ? "none" : draft.proxy.kind;
    if (proxyKind !== "none" && auth.value.kind === "oauth") return invalid("proxy", "OAuth cannot use a proxy. Pick None or change sign-in.");

    switch (proxyKind) {
      case "none": return { kind: "ok", value: { name, transport: { kind: "http", url, auth: auth.value } } };
      case "rayfish": return { kind: "ok", value: { name, transport: { kind: "rayfish_http", url, auth: auth.value } } };
      case "tailscale": return { kind: "ok", value: { name, transport: { kind: "tailscale_http", url, auth: auth.value } } };
      case "custom": {
        const proxy = draft.proxy.kind === "custom" ? draft.proxy.url.trim() : "";
        return proxy ? { kind: "ok", value: { name, transport: { kind: "proxied_http", url, auth: auth.value, proxy } } } : invalid("proxy", "Type the proxy URL");
      }
    }
  }

  const split = splitCommandLine(draft.line.trim());
  if (split.kind === "unclosed") return invalid("line", `Close the ${split.quote === "'" ? "single" : "double"} quote`);
  const [command, ...args] = split.words;
  if (!command) return invalid("line", "Command");
  if (!name) return invalid("name", "Name");
  const env = pairsOf(draft.env, "env", "variable");
  if (env.kind !== "ok") return env;
  if (local) {
    return { kind: "ok", value: { name, transport: { kind: "stdio", command, args, env: env.value, place: "mac", computer: null } } };
  }
  const stdio = { command, args, env: env.value, place: draft.place, computer: draft.place === "mac" ? draft.computer : null };
  return { kind: "ok", value: { name, transport: draft.secrets.length ? { kind: "stdio_with_secrets", ...stdio, secrets: draft.secrets } : { kind: "stdio", ...stdio } } };
}

/// The longest name the server takes for an added server, in characters.
export const MAX_SERVER_NAME = 60;

/// The new name for an added server, trimmed, or why it cannot be saved. `null` when it is
/// the name it has, so there is nothing to send.
export function checkServerName(typed: string, current: string): Checked<string> | null {
  const name = typed.trim();
  if (name === current) return null;
  if (!name) return invalid("name", "Type a name");
  if ([...name].length > MAX_SERVER_NAME) return invalid("name", `Keep it to ${MAX_SERVER_NAME} characters`);
  if (!/[\p{L}\p{N}]/u.test(name)) return invalid("name", "Use at least one letter or digit");
  return { kind: "ok", value: name };
}

// ---------- How an added server connects ----------

/// The line under a server's name in the list: its host, or the command a stdio server runs.
export function serverSubtitle(server: McpServer): string {
  const transport = server.transport;
  if (transport?.kind === "stdio") return joinCommandLine(transport.command, transport.args);
  try { return new URL(server.url).host || server.url; } catch { return server.url; }
}

/// How an HTTP server signs in, in words, with the names it sends and never a secret.
export function authSummary(auth: McpAuthInfo): string {
  switch (auth.kind) {
    case "none": return "No sign-in";
    case "oauth": return "OAuth sign-in";
    case "bearer": return "Bearer token";
    case "headers": return auth.names.length ? `Custom headers: ${auth.names.join(", ")}` : "Custom headers";
    case "basic": return `Basic, as ${auth.user}`;
    case "unknown": return "A method this app does not know";
  }
}

export const placeLabel = (place: McpPlace | "unknown") => place === "mac" ? "This Mac" : place === "server" ? "Thingy server" : "Unknown";

/// A stdio server's process in words; a failure is shown as an error with its reason.
export type ProcessLine = { kind: "note"; text: string } | { kind: "error"; text: string };

export function processLine(process: McpProcess): ProcessLine {
  switch (process.kind) {
    case "stopped": return { kind: "note", text: "Starts when needed" };
    case "running": return { kind: "note", text: "Running" };
    case "failed": return { kind: "error", text: process.reason };
    case "unknown": return { kind: "note", text: "Unknown" };
  }
}

/// Try the main site's favicon only for direct HTTPS connections on its mcp subdomain.
export function serverIcon(server: { url: string; icon_url: string | null; transport: { kind: string; proxy?: string | null } | null }): string | null {
  if (server.icon_url) return server.icon_url;
  if (server.transport?.kind !== "http" || server.transport.proxy || !URL.canParse(server.url)) return null;

  const url = new URL(server.url);
  if (url.protocol !== "https:" || url.port || !url.hostname.startsWith("mcp.")) return null;

  const { domain, subdomain, isIcann } = parse(url.hostname, { allowPrivateDomains: true });
  return isIcann && domain && subdomain === "mcp" ? `https://${domain}/favicon.ico` : null;
}

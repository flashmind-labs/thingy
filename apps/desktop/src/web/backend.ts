// Browser backend for Thingy: implements the Tauri invoke/Channel/listen/emit
// surface over thingy-server's /v1/ws msgpack WebSocket endpoint.
import QRCode from "qrcode";
import { encode as mpEncode, decode as mpDecode } from "@msgpack/msgpack";
import { getIdentity, resetIdentity, signLinkOfferBytes } from "./identity.ts";
import { renderMarkdownHtml } from "./markdown.ts";
import { copiedUntil, readShared, shareAnswer, shareFailure, shareRequest, uuidBytes, uuidText } from "./share-wire.ts";
import { ThingyWsClient } from "./ws-client.ts";
import { randomUuid } from "../ui/random-uuid.ts";
import type { Member, PendingMember, People } from "../settings/people-state.ts";
import type { WatchEvent } from "../settings/listeners-state.ts";
import { type Appearance, UNSET, mergeAppearance, readAppearance } from "../ui/appearance-state.ts";
import { MOBILE } from "../ui/platform.ts";
import { decisionWire } from "../chat/approvals.ts";
import type { BarEvent } from "../chat/runs.ts";
import { THINKING_LEVELS, type ThinkingLevel } from "../chat/thinking-state.ts";
import type { BrowserAct, BrowserView } from "../chat/browser-state.ts";
import { parseMapCard, parseTripCard } from "../chat/shown-state.ts";
import type { WebhookCall } from "../settings/webhooks-state.ts";
import { exportFilename, memoryExportSchema, serializeMemoryExport } from "../lists/memory-backend-state.ts";

export class WebChannel<T = unknown> {
  private static nextId = 1;
  id: number;
  onmessage: (message: T) => void = () => {};

  constructor() {
    this.id = WebChannel.nextId++;
  }
}

type EventHandler = (event: { payload: unknown }) => void;

const ADDRESS_STORAGE = "thingy.web.oauthCallback.v1";

// If this page was opened as an OAuth callback popup (`/auth/callback`),
// forward the query parameters back to the opener and close the window.
if (typeof window !== "undefined" && window.location?.pathname === "/auth/callback") {
  const params = new URLSearchParams(window.location.search);
  const payload = {
    type: "thingy-oauth-callback",
    code: params.get("code") ?? "",
    state: params.get("state") ?? "",
    client_id: params.get("client_id") ?? null,
    error: params.get("error_description") ?? params.get("error") ?? null,
    at: Date.now(),
  };
  try {
    window.opener?.postMessage(payload, window.location.origin);
  } catch {
    // Ignore cross-origin opener errors.
  }
  try {
    localStorage.setItem(ADDRESS_STORAGE, JSON.stringify(payload));
  } catch {
    // Ignore storage errors.
  }
  try {
    const channel = new BroadcastChannel("thingy-oauth");
    channel.postMessage(payload);
    channel.close();
  } catch {
    // Ignore BroadcastChannel errors.
  }
  window.close();
}

function parseOAuthCallbackInput(input: string, fallbackState: string): {
  code: string;
  state: string;
  client_id: string | null;
} {
  const trimmed = input.trim();
  if (!trimmed) throw new Error("Sign-in cancelled.");
  try {
    const url = new URL(trimmed);
    const err = url.searchParams.get("error_description") ?? url.searchParams.get("error");
    if (err) throw new Error(err);
    const code = url.searchParams.get("code");
    if (!code) throw new Error("Callback URL did not include an authorization code.");
    return {
      code,
      state: url.searchParams.get("state") ?? fallbackState,
      client_id: url.searchParams.get("client_id"),
    };
  } catch (e) {
    if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) throw e;
    return { code: trimmed, state: fallbackState, client_id: null };
  }
}

async function waitForPopupCallback(
  popup: Window | null,
  expectedState: string,
  timeoutMs = 300_000,
): Promise<{ code: string; state: string; client_id: string | null }> {
  return new Promise((resolve, reject) => {
    let done = false;
    let channel: BroadcastChannel | null = null;
    const finish = (err: Error | null, result?: { code: string; state: string; client_id: string | null }) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      clearInterval(poll);
      window.removeEventListener("message", onMessage);
      window.removeEventListener("storage", onStorage);
      try {
        channel?.close();
      } catch {
        // Ignore close errors.
      }
      if (err) reject(err);
      else if (result) resolve(result);
    };

    const handlePayload = (raw: unknown) => {
      if (!raw || typeof raw !== "object") return;
      const data = raw as Record<string, unknown>;
      if (data.type !== "thingy-oauth-callback") return;
      if (typeof data.error === "string" && data.error) {
        finish(new Error(data.error));
        return;
      }
      const code = typeof data.code === "string" ? data.code : "";
      const state = typeof data.state === "string" && data.state ? data.state : expectedState;
      const clientId = typeof data.client_id === "string" ? data.client_id : null;
      if (!code) return;
      finish(null, { code, state, client_id: clientId });
    };

    const onMessage = (ev: MessageEvent) => {
      if (ev.origin !== window.location.origin) return;
      handlePayload(ev.data);
    };
    const onStorage = (ev: StorageEvent) => {
      if (ev.key !== ADDRESS_STORAGE || !ev.newValue) return;
      try {
        handlePayload(JSON.parse(ev.newValue));
      } catch {
        // Ignore malformed storage values.
      }
    };

    window.addEventListener("message", onMessage);
    window.addEventListener("storage", onStorage);
    try {
      channel = new BroadcastChannel("thingy-oauth");
      channel.onmessage = ev => handlePayload(ev.data);
    } catch {
      // BroadcastChannel unavailable.
    }

    const poll = setInterval(() => {
      if (popup && popup.closed) {
        finish(new Error("Sign-in window was closed before finishing."));
      }
    }, 500);

    const timer = setTimeout(() => {
      finish(new Error("Timed out waiting for sign-in to finish."));
    }, timeoutMs);
  });
}

async function connectProviderInBrowser(provider: string): Promise<unknown> {
  const isLoopback =
    typeof window !== "undefined" &&
    window.location.protocol === "http:" &&
    window.location.hostname === "127.0.0.1" &&
    window.location.port !== "";

  const needsPasteFallback = provider === "chat_gpt" && !isLoopback;
  const redirectUri = needsPasteFallback
    ? "http://127.0.0.1:1455/auth/callback"
    : `${window.location.origin}/auth/callback`;

  const started = await client.call<{ auth_url: string; state: string; user_code: string | null }>("StartProviderAuth", {
    provider,
    redirect_uri: redirectUri,
  });

  // A sign-in with a code has no redirect: ask until it was approved in the opened tab.
  if (started.user_code) {
    window.open(started.auth_url, "_blank", "noopener,noreferrer");
    const deadline = Date.now() + 10 * 60_000;
    while (Date.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 5000));
      const status = await client.call<{ grok_connected: boolean | null }>("FinishProviderAuth", {
        provider,
        code: "",
        state: started.state,
        client_id: null,
      });
      if (status.grok_connected) return status;
    }
    throw new Error("Sign-in timed out waiting for approval. Try again.");
  }

  if (needsPasteFallback) {
    window.open(started.auth_url, "_blank", "noopener,noreferrer");
    const pasted = window.prompt(
      "Sign in to ChatGPT in the opened tab. When it redirects to http://127.0.0.1:1455/auth/callback?..., copy that full URL from the address bar and paste it here:",
    );
    if (!pasted) throw new Error("Sign-in cancelled.");
    const parsed = parseOAuthCallbackInput(pasted, started.state);
    return client.call("FinishProviderAuth", {
      provider,
      code: parsed.code,
      state: parsed.state,
      client_id: parsed.client_id,
    });
  }

  const popup = window.open(started.auth_url, "thingy-oauth", "width=560,height=720");
  if (!popup) {
    throw new Error("Pop-up blocked. Allow pop-ups for this site and try again.");
  }
  const cb = await waitForPopupCallback(popup, started.state);
  return client.call("FinishProviderAuth", {
    provider,
    code: cb.code,
    state: cb.state,
    client_id: cb.client_id,
  });
}

const listeners = new Map<string, Set<EventHandler>>();
const client = new ThingyWsClient();
let reconnecting = false;
let currentSession: string | null = null;
let signedOut = false;
let pendingTarget: unknown = null;
const APPEARANCE_KEY = "thingy.web.appearance.v2";
const OLD_APPEARANCE_KEY = "thingy.web.appearance.v1";
forgetOldAppearance();
let appearanceState: Appearance = readAppearance(readStoredJson<unknown>(APPEARANCE_KEY, UNSET)) ?? UNSET;

/// The first version always saved Classic dark, picked or not, and copied it
/// over the page's own pick: drop both, so the page follows the system.
function forgetOldAppearance() {
  try {
    if (localStorage.getItem(OLD_APPEARANCE_KEY) === null) return;
    localStorage.removeItem(OLD_APPEARANCE_KEY);
    localStorage.removeItem("thingy.skin");
  } catch {
    // Ignore storage errors.
  }
}

function readStoredJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (raw) return JSON.parse(raw) as T;
  } catch {
    // Ignore storage errors.
  }
  return fallback;
}

function writeStoredJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Ignore storage errors.
  }
}

export function webEmit<T>(event: string, payload: T): Promise<void> {
  const set = listeners.get(event);
  if (set) {
    for (const fn of [...set]) {
      try {
        fn({ payload });
      } catch (e) {
        console.warn(`web event listener (${event}):`, e);
      }
    }
  }
  return Promise.resolve();
}

export function webListen<T = unknown>(
  event: string,
  handler: (event: { payload: T }) => void,
): Promise<() => void> {
  let set = listeners.get(event);
  if (!set) {
    set = new Set();
    listeners.set(event, set);
  }
  const wrapped = handler as EventHandler;
  set.add(wrapped);
  return Promise.resolve(() => {
    set?.delete(wrapped);
  });
}

client.onConnectionChange(state => {
  reconnecting = state;
  void webEmit("server-reconnecting", state);
});

client.onEvent(event => {
  if (!Array.isArray(event)) return;
  const tag = event[0];
  if (tag === 1) {
    // AppEvent::Updated { last }
    void webEmit("sessions-changed", null);
    void webEmit("updated", { last: event[1] });
  } else if (tag === 0) {
    // AppEvent::Notice { id, notice }
    void webEmit("notice", { id: event[1], notice: event[2] });
    // News in no chat, such as a server that asks for a shared chat, does not say what it is about.
    if (typeof event[2] === "object" && event[2] !== null && "session_id" in event[2] && event[2].session_id === "") void webEmit("shares-changed", null);
    void webEmit("alerts-changed", null);
  }
});

function platformWire(): [number] {
  // Platform wire_enum: 0 Android, 1 Ios, 2 Macos
  return [MOBILE ? 1 : 2];
}

/// A level by its name, as the server reads it.
function thinkingWire(level: unknown): ThinkingLevel | null {
  return THINKING_LEVELS.find(known => known === level) ?? null;
}

/// The files of a prompt, which the page holds as base64, as the server reads them.
function uploads(files: unknown): { name: string; mime: string; data: Uint8Array }[] {
  if (!Array.isArray(files)) return [];
  return files.map(({ name, mime, data }: Record<string, unknown>) => ({ name: String(name), mime: String(mime), data: Uint8Array.from(atob(String(data)), char => char.charCodeAt(0)) }));
}

/// The panel watching the server's browser, at most one.
let browser: { send(up: unknown): void; cancel(): void } | null = null;
/// Counts watches, so one that opens after the panel closed ends at once.
let browserWatches = 0;

/// Shows the page of chat `session` in the server's browser into `channel` until `browser_unwatch`.
async function watchBrowser(session: string | null, channel: WebChannel<BrowserView>): Promise<void> {
  const watch = ++browserWatches;
  browser?.cancel();
  browser = null;
  const failed = () => { if (watch === browserWatches) channel.onmessage({ kind: "failed", message: "The connection to the browser was lost." }); };

  try {
    const opened = await client.stream<unknown>("WatchBrowser", { session_id: session, stuck: true, dialogs: true }, frame => {
      const view = browserView(frame);
      if (view) channel.onmessage(view);
    });
    if (watch !== browserWatches) return opened.cancel();
    browser = opened;
    opened.done.catch(failed);
  } catch {
    failed();
  }
}

/// Closes the listener's stream that is watched, if any. Replaced by each new one.
let stopWatching = () => {};

/// Shows what the stream of listener `id` says into `channel` until `stop_watching_listener`.
async function watchListener(id: string, channel: WebChannel<WatchEvent>): Promise<void> {
  stopWatching();
  let stopped = false;
  stopWatching = () => { stopped = true; };

  try {
    const opened = await client.stream<WatchEvent>("WatchListener", { id }, event => { if (!stopped) channel.onmessage(event); });
    if (stopped) return opened.cancel();
    stopWatching = () => { stopped = true; opened.cancel(); };
    await opened.done;
  } catch (error) {
    if (!stopped) channel.onmessage({ ended: { why: error instanceof Error ? error.message : String(error) } });
  }
}

/// A `BrowserEvent`, null for one this app does not know.
function browserView(raw: unknown): BrowserView | null {
  if (!Array.isArray(raw)) return null;
  const value: unknown = raw[1];
  switch (raw[0]) {
    case 0: {
      if (typeof value !== "object" || value === null || !("jpeg" in value) || !(value.jpeg instanceof Uint8Array)) return null;
      const { seq, width, height } = value as { seq?: unknown; width?: unknown; height?: unknown };
      if (typeof seq !== "number" || typeof width !== "number" || typeof height !== "number") return null;
      return { kind: "frame", seq, jpeg: base64(value.jpeg), width, height };
    }
    case 1: return typeof value === "string" ? { kind: "page", url: value } : null;
    case 2: return { kind: "control", user: value === true };
    case 3: return { kind: "closed" };
    case 4: return { kind: "unavailable" };
    case 5: return { kind: "stuck" };
    case 6: return { kind: "dialog", message: typeof value === "string" ? value : null };
    default: return null;
  }
}

function base64(bytes: Uint8Array): string {
  let text = "";
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return btoa(text);
}

/// `act` as a `BrowserInput`: its number, then its fields in order.
function browserInput(act: BrowserAct): unknown[] {
  switch (act.kind) {
    case "drawn": return [0, act.seq];
    case "size": return [1, act.width, act.height];
    case "take_over": return [2];
    case "hand_back": return [3];
    case "pointer_move": return [4, act.x, act.y];
    case "pointer_down": return [5, act.x, act.y, act.right, act.clicks];
    case "pointer_up": return [6, act.x, act.y, act.right, act.clicks];
    case "wheel": return [7, act.x, act.y, act.dx, act.dy];
    case "key_down": return [8, act.key, act.code, act.modifiers];
    case "key_up": return [9, act.key, act.code, act.modifiers];
    case "text": return [10, act.text];
    case "answer_dialog": return [11, act.accept];
  }
}

function parseRunEvent(
  raw: unknown,
  segments: Map<number, string>,
  segmentIndex: { current: number },
  onEvent: WebChannel<BarEvent>,
): void {
  if (!Array.isArray(raw)) return;
  const tag = raw[0];

  switch (tag) {
    case 7: {
      // RunStarted { run_id, session_id }
      onEvent.onmessage({
        kind: "started",
        run_id: String(raw[1] ?? ""),
        session_id: String(raw[2] ?? ""),
      });
      return;
    }
    case 0: {
      // TextDelta { delta }
      const seg = segmentIndex.current;
      const nextText = (segments.get(seg) ?? "") + String(raw[1] ?? "");
      segments.set(seg, nextText);
      onEvent.onmessage({
        kind: "text",
        segment: seg,
        html: renderMarkdownHtml(nextText),
      });
      return;
    }
    case 8: {
      // ReasoningDelta { delta }
      onEvent.onmessage({ kind: "reasoning", delta: String(raw[1] ?? "") });
      return;
    }
    case 1: {
      // ToolStarted { name, call_id, description }
      if (segments.has(segmentIndex.current)) {
        segmentIndex.current += 1;
      }
      const name = String(raw[1] ?? "");
      const callId = String(raw[2] ?? "");
      const description = String(raw[3] ?? "");
      const sep = callId.indexOf("::");
      onEvent.onmessage({
        kind: "tool_started",
        call_id: callId,
        name,
        description,
        parent: sep > 0 ? callId.slice(0, sep) : null,
      });
      return;
    }
    case 15: {
      // AgentStarted { call_id, model, task }
      onEvent.onmessage({
        kind: "agent_started",
        call_id: String(raw[1] ?? ""),
        model: String(raw[2] ?? ""),
        task: String(raw[3] ?? ""),
      });
      return;
    }
    case 2: {
      // ToolResult { name, call_id, output, success }
      const name = String(raw[1] ?? "");
      const callId = String(raw[2] ?? "");
      const output = String(raw[3] ?? "");
      const success = Boolean(raw[4]);
      const sep = callId.indexOf("::");
      onEvent.onmessage({
        kind: "tool_result",
        call_id: callId,
        name,
        success,
        parent: sep > 0 ? callId.slice(0, sep) : null,
        agent: null,
        map: parseMapCard(name, success, output),
        trip: parseTripCard(name, success, output),
        output,
      } as BarEvent);
      return;
    }
    case 12: {
      // Sources { sources }
      onEvent.onmessage({
        kind: "sources",
        sources: Array.isArray(raw[1]) ? raw[1] : [],
      });
      return;
    }
    case 11: {
      // Transcript { text }
      onEvent.onmessage({ kind: "transcript", text: String(raw[1] ?? "") });
      return;
    }
    case 13: {
      onEvent.onmessage({ kind: "compacting" });
      return;
    }
    case 14: {
      onEvent.onmessage({ kind: "compacted" });
      return;
    }
    case 16: {
      // ReadShared {}
      onEvent.onmessage({ kind: "read_shared" });
      return;
    }
    case 17: {
      // ToolArguments { call_id, arguments }
      onEvent.onmessage({ kind: "tool_arguments", call_id: String(raw[1] ?? ""), arguments: String(raw[2] ?? "") });
      return;
    }
    case 4: {
      // Error { message }
      onEvent.onmessage({ kind: "error", message: String(raw[1] ?? "Run failed") });
      return;
    }
    case 6: {
      // RunFinished { status, updated_at }
      onEvent.onmessage({ kind: "finished", status: String(raw[1] ?? "completed") });
      return;
    }
    default:
      return;
  }
}

/// The chats another person shared, as the lists said so far.
const sharedChats = new Set<string>();
/// The chats of the last list, so one it did not name is asked for again.
let listedChats = new Set<string>();
function noteChats(listed: unknown): unknown {
  if (!Array.isArray(listed)) return listed;
  listedChats = new Set();

  for (const chat of listed as { id?: unknown; shared_from?: unknown }[]) {
    if (typeof chat.id !== "string") continue;
    listedChats.add(chat.id);
    if (typeof chat.shared_from === "string") sharedChats.add(chat.id);
  }

  return listed;
}

/// The messages of chat `id` as the page shows them, with those of another person marked, and the
/// replies that can repeat one. Without knowing whose the messages are, the chat does not open.
async function openHistory(id: string): Promise<unknown[]> {
  if (!listedChats.has(id)) noteChats(await client.call("ListSessions", {}));
  const call = (op: string, payload: Record<string, unknown>) => client.call<never>(op, payload);
  const shared = sharedChats.has(id);
  const [entries, until, read] = await Promise.all([
    client.call<unknown>("GetSession", { id, slim: true }),
    shared ? copiedUntil(id, call) : null,
    // All of a shared chat is held.
    shared ? () => true : readShared(id, call),
  ]);
  return shapeHistory(Array.isArray(entries) ? entries : [], until, read);
}

/// Whether `entries[index]` is a webhook's post, which `GetSession` does not mark: a reply that no
/// model made, right after a routine's line.
function isPosted(entries: readonly unknown[], index: number): boolean {
  const entry = entries[index], before = entries[index - 1];
  return Array.isArray(entry) && entry[0] === 1 && Array.isArray(before) && before[0] === 2
    && Array.isArray(entry[3]) && entry[3].length === 0 && !entry[5] && !entry[6];
}

function shapeHistory(entries: unknown[], copiedUntil: number | null, readShared: (at: number | null) => boolean): unknown[] {
  const copied = (at: unknown) => copiedUntil !== null && typeof at === "number" && at <= copiedUntil;
  const turns: unknown[] = [];

  for (const [index, raw] of entries.entries()) {
    if (Array.isArray(raw)) {
      const tag = raw[0];
      if (tag === 0) {
        // HistoryEntry::User { content, timestamp, auto }
        const content = typeof raw[1] === "string" ? raw[1] : "";
        const at = typeof raw[2] === "number" ? raw[2] : Date.now();
        const auto = raw[3] && typeof raw[3] === "object" ? (raw[3] as Record<string, unknown>) : null;
        turns.push({
          role: "user",
          text: content,
          html: renderMarkdownHtml(content, "other"),
          at,
          images: [],
          model: typeof auto?.model === "string" ? auto.model : "",
          thinking: typeof auto?.thinking === "string" ? auto.thinking : "",
          copied: copied(raw[2]),
        });
      } else if (tag === 1) {
        // HistoryEntry::Assistant { content, timestamp, tools, memory_score, reasoning, model }
        const content = typeof raw[1] === "string" ? raw[1] : "";
        const at = typeof raw[2] === "number" ? raw[2] : null;
        const tools = Array.isArray(raw[3]) ? raw[3] : [];
        const reasoning = typeof raw[5] === "string" ? raw[5] : "";
        const model = typeof raw[6] === "string" ? raw[6] : "";
        const outside = copied(raw[2]) || isPosted(entries, index);
        const steps: unknown[] = [];

        if (reasoning) {
          steps.push({ kind: "thinking", text: reasoning });
        }

        for (const t of tools) {
          if (!t || typeof t !== "object") continue;
          const tool = t as Record<string, unknown>;
          const name = typeof tool.name === "string" ? tool.name : "";
          const callId = typeof tool.call_id === "string" ? tool.call_id : "";
          const output = typeof tool.output === "string" ? tool.output : "";
          const success = Boolean(tool.success);
          steps.push({
            kind: "tool",
            call_id: callId,
            name,
            label: null,
            success,
            route: name === "get_route" && callId ? callId : null,
            shown: name === "show" && callId ? callId : null,
            agent: null,
            map: parseMapCard(name, success, output),
            trip: parseTripCard(name, success, output),
            output,
            unloaded: typeof tool.message === "number" ? tool.message : null,
            arguments: null,
          });
        }

        if (content) {
          steps.push({ kind: "text", html: renderMarkdownHtml(content, outside ? "other" : "thingy") });
        }

        turns.push({
          role: "assistant",
          at,
          steps,
          replies: [],
          model,
          cut_short: false,
          stopped: null,
          copied: outside,
          posted: isPosted(entries, index),
          read_shared: readShared(at),
        });
      } else if (tag === 2) {
        // HistoryEntry::Scheduled { label, timestamp }
        const label = typeof raw[1] === "string" ? raw[1] : "";
        turns.push({ role: "scheduled", label });
      }
      continue;
    }

    if (!raw || typeof raw !== "object") continue;
    const entry = raw as Record<string, unknown>;
    const role = typeof entry.role === "string" ? entry.role : "";
    const content = typeof entry.content === "string" ? entry.content : "";
    const at = typeof entry.timestamp === "number" ? entry.timestamp : Date.now();

    if (role === "user") {
      turns.push({
        role: "user",
        text: content,
        html: renderMarkdownHtml(content, "other"),
        at,
        images: [],
        model: typeof entry.model === "string" ? entry.model : "",
        thinking: "",
        copied: copied(at),
      });
    } else if (role === "assistant") {
      const steps: unknown[] = [];
      if (content) {
        steps.push({ kind: "text", html: renderMarkdownHtml(content, copied(at) ? "other" : "thingy") });
      }
      turns.push({
        role: "assistant",
        at,
        steps,
        replies: [],
        model: typeof entry.model === "string" ? entry.model : "",
        cut_short: false,
        stopped: null,
        copied: copied(at),
        read_shared: readShared(at),
      });
    }
  }

  return turns;
}

function formatJoinCode(code: string): string {
  const clean = code.trim();
  return clean.length === 10 && /^[a-z0-9]+$/i.test(clean)
    ? `${clean.slice(0, 5)}-${clean.slice(5)}`
    : clean;
}

/// `GetServerPeople`'s answer as it is on the wire, where a time is seconds and nanoseconds.
interface WireTime { secs_since_epoch: number; nanos_since_epoch: number }
interface ServerPeople {
  admin: boolean;
  members: (Omit<Member, "joined_at"> & { joined_at: WireTime })[];
  invites: (Omit<PendingMember, "expires_at"> & { expires_at: WireTime })[];
  uses: People["uses"];
}

function peopleView(people: ServerPeople): People {
  const at = (time: WireTime) => time.secs_since_epoch * 1000;
  return {
    ...people,
    members: people.members.map(member => ({ ...member, joined_at: at(member.joined_at) })),
    invites: people.invites.map(invite => ({ ...invite, expires_at: at(invite.expires_at) })),
  };
}

/// `ListWebhookCalls`' answer as it is on the wire.
interface WireWebhookCalls { calls: (Omit<WebhookCall, "at"> & { at: WireTime })[]; more: boolean }

function parseExpiresIn(expiresAt: unknown, fallback = 600): number {
  if (typeof expiresAt === "number" && Number.isFinite(expiresAt)) {
    const secs = expiresAt > 1e12 ? Math.floor(expiresAt / 1000) : expiresAt;
    return Math.max(0, secs - Math.floor(Date.now() / 1000));
  }
  if (expiresAt && typeof expiresAt === "object" && "secs_since_epoch" in expiresAt) {
    const secs = Number((expiresAt as { secs_since_epoch: unknown }).secs_since_epoch);
    if (Number.isFinite(secs)) {
      return Math.max(0, secs - Math.floor(Date.now() / 1000));
    }
  }
  return fallback;
}

function parseScannedSignIn(raw: string): { address: string | null; code: string | null } {
  const input = raw.trim();
  if (!input || input.length > 2048) {
    throw new Error("Scan a Thingy server or device invitation.");
  }
  if (input.startsWith("thingy-pair:")) {
    const rest = input.slice("thingy-pair:".length);
    const idx = rest.indexOf(":");
    if (idx <= 0) throw new Error("Scan a Thingy server or device invitation.");
    const server = rest.slice(0, idx);
    const code = rest.slice(idx + 1);
    if (!/^[0-9a-f]{64}$/i.test(server) || !code) {
      throw new Error("Scan a Thingy server or device invitation.");
    }
    return { address: `iroh:${server.toLowerCase()}`, code };
  }
  if (input.toLowerCase().startsWith("thingy://assistant")) {
    const url = new URL(input);
    return {
      address: url.searchParams.get("address"),
      code: url.searchParams.get("code"),
    };
  }
  const bareHex = input.startsWith("iroh:") ? input.slice(5) : input;
  if (/^[0-9a-f]{64}$/i.test(bareHex)) {
    return { address: `iroh:${bareHex.toLowerCase()}`, code: null };
  }
  const compact = input.replace(/-/g, "");
  if (/^[a-z0-9]{10}$/i.test(compact)) {
    return { address: null, code: input };
  }
  throw new Error("Scan a Thingy server or device invitation.");
}

/// A kept file as base64, read part by part as the apps do.
async function fileData(id: string): Promise<string> {
  const parts: string[] = [];
  let offset = 0, size = Infinity;

  while (offset < size) {
    const part = await client.call<{ data: Uint8Array; size: number }>("GetFile", { id, offset }).catch((error: unknown) => {
      // The apps say a missing file in these words.
      throw error instanceof Error && error.message === "Not found" ? "No longer available" : error;
    });
    size = Number(part.size);
    if (!part.data.length && offset < size) throw new Error("The server sent an empty part of the file.");
    offset += part.data.length;
    for (let at = 0; at < part.data.length; at += 8192) parts.push(String.fromCharCode(...part.data.subarray(at, at + 8192)));
  }
  return btoa(parts.join(""));
}

function strArg(args: Record<string, unknown>, key: string): string {
  const value = args[key];
  return typeof value === "string" ? value : "";
}

function optStrArg(args: Record<string, unknown>, key: string): string | null {
  const value = args[key];
  return typeof value === "string" && value.length > 0 ? value : null;
}

function boolArg(args: Record<string, unknown>, key: string, fallback = false): boolean {
  const value = args[key];
  return typeof value === "boolean" ? value : fallback;
}

function numArg(args: Record<string, unknown>, key: string, fallback = 0): number {
  const value = args[key];
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

async function computeStatus(): Promise<Record<string, unknown>> {
  let link: "linked" | "unlinked" | "revoked" = "unlinked";
  if (!signedOut) {
    try {
      await client.ensureConnected();
      if (client.getRefusal() === "revoked") {
        link = "revoked";
      } else if (client.isGuestSession()) {
        link = "unlinked";
      } else {
        link = "linked";
      }
    } catch {
      link = client.getRefusal() === "revoked" ? "revoked" : "unlinked";
    }
  }

  return {
    link,
    session: currentSession,
    signed_out: signedOut,
    server: true,
    live: false,
    needs_address: false,
    avatar: false,
  };
}

let linkPollTimer: ReturnType<typeof setInterval> | null = null;

function stopLinkPoll(): void {
  if (linkPollTimer !== null) {
    clearInterval(linkPollTimer);
    linkPollTimer = null;
  }
}

function startLinkPoll(expiresInSecs = 600): void {
  stopLinkPoll();
  const deadline = Date.now() + expiresInSecs * 1000;
  let busy = false;
  linkPollTimer = setInterval(() => {
    if (signedOut || Date.now() > deadline) {
      stopLinkPoll();
      return;
    }
    if (busy) return;
    busy = true;
    void client
      .reauth()
      .then(() => {
        if (!client.isGuestSession()) {
          stopLinkPoll();
          void webEmit("link-state", "linked");
          void webEmit("reconnected", null);
        }
      })
      .catch(() => {})
      .finally(() => {
        busy = false;
      });
  }, 2000);
}

export async function webInvoke<T = unknown>(
  cmd: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  const share = shareRequest(cmd, args);
  if (share) return shareAnswer(await client.call(share.op, share.payload).catch((error: unknown) => shareFailure(cmd, error))) as T;

  switch (cmd) {
    // The page was not opened with a share link: a browser hands none to it.
    case "take_share_link":
      return [] as T;

    // ---------- Status, Identity, Connection & Linking ----------
    case "status":
      return (await computeStatus()) as T;

    case "assistant": {
      const identity = await getIdentity();
      return {
        address: client.getServerUrl(),
        source: "saved",
        key: identity.publicHex,
      } as T;
    }

    case "connect_assistant": {
      const address = strArg(args, "address");
      if (address.startsWith("http://") || address.startsWith("https://")) {
        client.setServerUrl(address);
      }
      signedOut = false;
      await client.ensureConnected();
      return (await computeStatus()) as T;
    }

    case "server_connection": {
      if (boolArg(args, "retry")) {
        void client.ensureConnected().catch(() => {});
      }
      return reconnecting as T;
    }

    case "chat_sync_status":
      return { kind: "idle" } as T;

    case "sign_in": {
      signedOut = false;
      await client.ensureConnected();
      const status = await computeStatus();
      void webEmit("link-state", status.link);
      return status as T;
    }

    case "sign_out": {
      stopLinkPoll();
      signedOut = true;
      client.disconnect();
      void webEmit("link-state", "unlinked");
      return undefined as T;
    }

    case "unlink":
    case "start_over": {
      stopLinkPoll();
      signedOut = false;
      client.disconnect();
      await resetIdentity();
      void webEmit("link-state", "unlinked");
      return undefined as T;
    }

    case "link_offer": {
      if (!client.isGuestSession()) {
        const invite = await client.call<{
          code: string;
          uri?: string;
          expires_at?: unknown;
          expires_in?: number;
        }>("InviteDevice", { name: "Device" });
        const serverId = client.getServerId();
        const uri = serverId ? `thingy-pair:${serverId}:${invite.code}` : (invite.uri || invite.code);
        return {
          uri,
          code: formatJoinCode(invite.code),
          qr_svg: await QRCode.toString(uri, { type: "svg", margin: 1 }).catch(() => ""),
          expires_in: typeof invite.expires_in === "number" ? invite.expires_in : parseExpiresIn(invite.expires_at, 600),
        } as T;
      }
      const identity = await getIdentity();
      const serverId = client.getServerId();
      if (serverId) {
        const name = "Browser";
        const signedAt = Math.floor(Date.now() / 1000);
        const signature = signLinkOfferBytes(identity, serverId, name, signedAt);
        const encoded = mpEncode([identity.publicBytes, name, signedAt, signature]);
        let bin = "";
        for (let i = 0; i < encoded.length; i++) bin += String.fromCharCode(encoded[i]!);
        const b64url = btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
        const uri = `thingy-link:${b64url}`;
        startLinkPoll(600);
        return {
          uri,
          code: identity.publicHex.slice(0, 6).toUpperCase(),
          qr_svg: await QRCode.toString(uri, { type: "svg", margin: 1 }).catch(() => ""),
          expires_in: 600,
        } as T;
      }
      const uri = `thingy://link?key=${identity.publicHex}`;
      return {
        uri,
        code: identity.publicHex.slice(0, 12),
        qr_svg: await QRCode.toString(uri, { type: "svg", margin: 1 }).catch(() => ""),
        expires_in: 300,
      } as T;
    }

    case "approve_device_link": {
      const raw = strArg(args, "value").trim();
      if (!raw.startsWith("thingy-link:")) throw new Error("not a link code");
      const b64 = raw.slice("thingy-link:".length).replace(/-/g, "+").replace(/_/g, "/");
      const padded = b64 + "=".repeat((4 - (b64.length % 4)) % 4);
      const bin = atob(padded);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      const decoded = mpDecode(bytes) as [Uint8Array, string, number, Uint8Array];
      if (!Array.isArray(decoded) || decoded.length !== 4) throw new Error("not a link code");
      const linked = await client.call<{ name?: string }>("LinkDevice", {
        offer: {
          device: decoded[0],
          name: decoded[1],
          signed_at: decoded[2],
          signature: decoded[3],
        },
      });
      return (linked?.name ?? "Device") as T;
    }

    case "join_account": {
      const code = strArg(args, "code");
      let name = "your account";
      try {
        const preview = await client.call<{ name?: string }>("PeekInvite", { code });
        if (preview?.name) name = preview.name;
      } catch {
        // Proceed straight to JoinAccount even if preview fails.
      }
      await client.call("JoinAccount", { code });
      stopLinkPoll();
      signedOut = false;
      await client.reauth();
      void webEmit("link-state", "linked");
      void webEmit("reconnected", null);
      return name as T;
    }

    case "scan_assistant":
      return parseScannedSignIn(strArg(args, "value")) as T;

    case "invite_phone": {
      const name = strArg(args, "name") || "Browser";
      const invite = await client.call<{
        code: string;
        uri?: string;
        expires_at?: unknown;
        expires_in?: number;
      }>("InviteDevice", { name });
      const serverId = client.getServerId();
      const pairUri = serverId ? `thingy-pair:${serverId}:${invite.code}` : (invite.uri || invite.code);
      return {
        code: formatJoinCode(invite.code),
        qr_svg: await QRCode.toString(pairUri, { type: "svg", margin: 1 }).catch(() => ""),
        expires_in: typeof invite.expires_in === "number" ? invite.expires_in : parseExpiresIn(invite.expires_at, 600),
      } as T;
    }

    case "list_devices": {
      try {
        const linked = await client.call<Array<{
          id: string;
          name: string;
          kind: string | Record<string, unknown>;
          primary: boolean;
          this_device: boolean;
        }>>("ListDevices", {});
        const devices = (Array.isArray(linked) ? linked : []).map(d => {
          const kind = typeof d.kind === "string"
            ? d.kind.toLowerCase()
            : ("Phone" in d.kind || "phone" in d.kind ? "phone" : "desktop");
          return { id: d.id, name: d.name, kind, primary: Boolean(d.primary), this_device: Boolean(d.this_device) };
        });
        return { devices, server: "answered" } as T;
      } catch {
        return { devices: [], server: "unreachable" } as T;
      }
    }

    case "remove_device":
      return (await client.call("RemoveDevice", { id: strArg(args, "id") })) as T;

    case "use_here": {
      await client.reauth();
      if (!client.isGuestSession()) {
        stopLinkPoll();
        void webEmit("link-state", "linked");
        void webEmit("reconnected", null);
        return undefined as T;
      }
      throw new Error("Scan the QR code from your phone or enter a join code to link this browser.");
    }

    // ---------- Chats & Runs ----------
    case "list_sessions":
      return noteChats(await client.call("ListSessions", {})) as T;

    case "search_sessions":
      return (await client.call("SearchSessions", { query: strArg(args, "query") })) as T;

    case "new_chat": {
      currentSession = randomUuid();
      return currentSession as T;
    }

    case "open_session": {
      const id = strArg(args, "id");
      currentSession = id;
      return (await openHistory(id)) as T;
    }

    case "tool_output": {
      const reply = await client.call<Record<string, unknown>>("GetToolOutput", { message_id: numArg(args, "message") });
      return (typeof reply.output === "string" ? reply.output : "") as T;
    }

    case "file_data":
      return (await fileData(strArg(args, "id"))) as T;

    case "picture":
    case "picture_thumb": {
      const mime = strArg(args, "mime") || "image/png";
      const b64 = await fileData(strArg(args, "id"));
      return `data:${mime};base64,${b64}` as T;
    }

    case "pin_session":
      return (await client.call("PinSession", {
        id: strArg(args, "id"),
        pinned: boolArg(args, "pinned"),
      })) as T;

    case "reorder_pinned_sessions": {
      const ids = (Array.isArray(args?.ids) ? args.ids : []).map(uuidBytes);
      return (await client.call("ReorderPinnedSessions", { ids })) as T;
    }

    case "chat_pick":
      return (await client.call("GetChatPick", { chat: uuidBytes(args.id) })) as T;

    case "set_chat_pick":
      return (await client.call("SetChatPick", { chat: uuidBytes(args.id), pick: args.pick })) as T;

    case "chat_draft":
      return (await client.call("GetChatDraft", { chat: uuidBytes(args.id) })) as T;

    case "set_chat_draft":
      return (await client.call("SetChatDraft", { chat: uuidBytes(args.id), draft: strArg(args, "draft") })) as T;

    case "archive_session":
      return (await client.call("ArchiveSession", {
        id: strArg(args, "id"),
        archived: boolArg(args, "archived"),
      })) as T;

    case "list_highlights":
      // A server from before highlights does not know the request: null, as the app answers.
      return (await client.call("ListHighlights", {}).catch(() => null)) as T;

    case "find_site_icon":
      // A server from before link icons does not know the request: null, as the app answers.
      return (await client.call("FindSiteIcon", { site: strArg(args, "site") }).catch(() => null)) as T;

    case "add_highlight":
      return (await client.call("AddHighlight", args?.highlight as Record<string, unknown>)) as T;

    case "remove_highlight":
      return (await client.call("RemoveHighlight", { id: strArg(args, "id") })) as T;

    case "rename_session":
      return (await client.call("RenameSession", {
        id: strArg(args, "id"),
        title: strArg(args, "title"),
      })) as T;

    case "delete_session":
      return (await client.call("DeleteSession", { id: strArg(args, "id") })) as T;

    case "delete_turns_from":
      return (await client.call("DeleteTurnsFrom", {
        session_id: strArg(args, "session"),
        timestamp: numArg(args, "timestamp"),
      })) as T;

    case "read_session":
      return (await client.call("ReadSession", { id: strArg(args, "id") })) as T;

    case "unread_session":
      return (await client.call("UnreadSession", { id: strArg(args, "id") })) as T;

    case "active_run": {
      const run = await client.call<Record<string, unknown> | null>("ActiveRun", { session_id: uuidBytes(args.session) });
      if (!run) return null as T;
      return { id: run.id, scheduled: run.scheduled ?? null } as T;
    }

    case "active_runs":
      return (await client.call("ListActiveRuns", {})) as T;

    case "send_prompt": {
      const sessionId = optStrArg(args, "session") ?? randomUuid();
      currentSession = sessionId;
      const onEvent = args.onEvent as WebChannel<BarEvent> | undefined;
      const segments = new Map<number, string>();
      const segIdx = { current: 0 };

      const payload: Record<string, unknown> = {
        session_id: uuidBytes(sessionId),
        request_id: uuidBytes(randomUuid()),
        message: strArg(args, "message"),
        images: Array.isArray(args.images) ? args.images : [],
        model: null,
        thinking: null,
        platform: platformWire(),
        files: uploads(args.files),
        mentions: Array.isArray(args.mentions) ? args.mentions : [],
        research: false,
        voice: null,
        spoken: false,
        screen: null,
        progress: true,
        thinking_pick: thinkingWire(args.thinking),
        model_pick: optStrArg(args, "model"),
        secrets: true,
        choices: true,
        browser: true,
        trips: true,
        openui: true,
        bot_id: optStrArg(args, "botId"),
        agents: true,
        read_shared: true,
        tool_arguments: true,
      };

      const { done } = await client.stream<unknown>("Chat", payload, frame => {
        if (onEvent) {
          // Chat stream frames are `Event { seq, event: RunEvent }`
          const runEvent =
            frame && typeof frame === "object" && "event" in frame
              ? (frame as { event: unknown }).event
              : frame;
          parseRunEvent(runEvent, segments, segIdx, onEvent);
        }
      });
      await done;
      return sessionId as T;
    }

    case "edit_image": {
      const sessionId = optStrArg(args, "session") ?? randomUuid();
      const extraModels = Array.isArray(args.extraModels)
        ? args.extraModels.filter((item): item is string => typeof item === "string")
        : [];
      const raw = await client.call<{
        session_id: Uint8Array | string;
        file: unknown;
        extra_files?: unknown[];
        model: string | null;
        cost_usd: string | null;
        failure: unknown;
        input_tokens?: number | null;
        output_tokens?: number | null;
        total_tokens?: number | null;
      }>("EditImage", {
        session_id: uuidBytes(sessionId),
        request_id: uuidBytes(randomUuid()),
        base_file_id: optStrArg(args, "baseFileId"),
        base_image: optStrArg(args, "baseImage"),
        guide_image: optStrArg(args, "guideImage"),
        user_message: strArg(args, "userMessage"),
        prompt: strArg(args, "prompt"),
        model: optStrArg(args, "model"),
        size: optStrArg(args, "size"),
        edit_boxes: Array.isArray(args.editBoxes) ? args.editBoxes : [],
        edit_polygons: Array.isArray(args.editPolygons) ? args.editPolygons : [],
        crop_edit: boolArg(args, "cropEdit"),
        name: optStrArg(args, "name"),
        mentions: Array.isArray(args.mentions) ? args.mentions : [],
        bot_id: optStrArg(args, "botId"),
        reference_file_id: optStrArg(args, "referenceFileId"),
        reference_image: optStrArg(args, "referenceImage"),
        expand_padding: args.expandPadding ?? null,
        extra_models: extraModels,
      });
      const resolvedId = raw.session_id instanceof Uint8Array
        ? uuidText(raw.session_id)
        : String(raw.session_id || sessionId);
      if (raw.file) currentSession = resolvedId;
      return {
        session_id: resolvedId,
        file: raw.file ?? null,
        extra_files: Array.isArray(raw.extra_files) ? raw.extra_files : [],
        model: raw.model ?? null,
        cost_usd: raw.cost_usd ?? null,
        failure: raw.failure ?? null,
        input_tokens: typeof raw.input_tokens === "number" ? raw.input_tokens : null,
        output_tokens: typeof raw.output_tokens === "number" ? raw.output_tokens : null,
        total_tokens: typeof raw.total_tokens === "number" ? raw.total_tokens : null,
      } as T;
    }

    case "rerun_prompt": {
      const sessionId = strArg(args, "session");
      const at = numArg(args, "at");
      if (at > 0) {
        await client.call("DeleteTurnsFrom", { session_id: sessionId, timestamp: at });
      }
      return webInvoke<T>("send_prompt", {
        session: sessionId,
        message: strArg(args, "text"),
        mentions: args.mentions,
        thinking: args.thinking,
        model: args.model,
        onEvent: args.onEvent,
      });
    }

    case "follow_run": {
      const runId = strArg(args, "runId");
      const onEvent = args.onEvent as WebChannel<BarEvent> | undefined;
      const segments = new Map<number, string>();
      const segIdx = { current: 0 };
      const { done } = await client.stream<unknown>(
        "GetEvents",
        { run_id: runId, after: 0, progress: true, secrets: true, choices: true, agents: true, read_shared: true, tool_arguments: true },
        frame => {
          if (onEvent) {
            const runEvent =
              frame && typeof frame === "object" && "event" in frame
                ? (frame as { event: unknown }).event
                : frame;
            parseRunEvent(runEvent, segments, segIdx, onEvent);
          }
        },
      );
      await done;
      return undefined as T;
    }

    case "browser_watch":
      await watchBrowser(typeof args.session === "string" ? args.session : null, args.onEvent as WebChannel<BrowserView>);
      return undefined as T;
    case "browser_input":
      browser?.send(browserInput(args.act as BrowserAct));
      return undefined as T;
    case "browser_field": {
      const field = await client.call<unknown>("GetBrowserField", { session_id: strArg(args, "session") });
      return (["nothing", "text", "password"][Array.isArray(field) && typeof field[0] === "number" ? field[0] : 0] ?? "nothing") as T;
    }
    case "browser_page":
      await client.call("UseBrowserPage", { session_id: strArg(args, "session"), act: [["reload", "reopen", "close"].indexOf(strArg(args, "act"))] });
      return undefined as T;
    case "browser_unwatch":
      browserWatches++;
      browser?.cancel();
      browser = null;
      return undefined as T;

    case "cancel_run":
      return (await client.call("CancelRun", { id: strArg(args, "runId") })) as T;

    case "steer_run":
      return (await client.call("SteerRun", {
        run_id: strArg(args, "runId"),
        message: strArg(args, "message"),
        mentions: Array.isArray(args.mentions) ? args.mentions : [],
      })) as T;

    case "drop_steer":
      return (await client.call("DropSteer", { run_id: strArg(args, "runId") })) as T;

    case "steer_run_with":
      return (await client.call("SteerRunWith", {
        run_id: strArg(args, "runId"),
        id: strArg(args, "id") || randomUuid(),
        message: strArg(args, "message"),
        images: Array.isArray(args.images) ? args.images : [],
        files: uploads(args.files),
        mentions: Array.isArray(args.mentions) ? args.mentions : [],
      })) as T;

    case "drop_steer_with":
      return (await client.call("DropSteerWith", {
        run_id: strArg(args, "runId"),
        id: strArg(args, "id"),
      })) as T;

    case "stop_agent":
      return (await client.call("StopAgent", {
        run_id: strArg(args, "runId"),
        agent: strArg(args, "agent"),
      })) as T;

    case "answer_approval":
      return (await client.call("AnswerApproval", {
        session_id: uuidBytes(args.session),
        query_id: strArg(args, "queryId"),
        ...decisionWire(args.decision),
        secrets: true,
        choices: true,
        browser: true,
        trips: true,
        openui: true,
      })) as T;

    case "answer_choice":
      return (await client.call("AnswerChoice", {
        session_id: strArg(args, "session"),
        query_id: strArg(args, "queryId"),
        selected: Array.isArray(args.selected) ? args.selected : [],
        other: optStrArg(args, "other"),
      })) as T;

    case "answer_secret":
      return (await client.call("AnswerSecret", {
        session_id: strArg(args, "session"),
        query_id: strArg(args, "queryId"),
        value: optStrArg(args, "value"),
      })) as T;

    case "session_files":
      return (await client.call("GetSessionFiles", { session_id: strArg(args, "session") })) as T;

    case "session_memories":
      return (await client.call("GetSessionMemories", { session_id: uuidBytes(args.id) })) as T;

    case "session_sources":
      return (await client.call("GetSessionSources", { session_id: strArg(args, "session") })) as T;

    case "session_agents":
      return (await client.call("GetSessionAgents", { session_id: strArg(args, "session") })) as T;

    case "saved_prompts": {
      const entries = await client.call<unknown[]>("GetSession", { id: strArg(args, "id"), slim: true });
      return entries.flatMap(entry => {
        if (!Array.isArray(entry) || entry[0] !== 0) return [];
        const [, text, at] = entry;
        return typeof text === "string" && typeof at === "number" ? [{ text, at }] : [];
      }) as T;
    }

    case "suggest_prompts":
      return (await client.call("SuggestPrompts", { refresh: boolArg(args, "refresh") })) as T;

    case "prompt_markup":
    case "document_html":
      return renderMarkdownHtml(strArg(args, "text"), "other") as T;

    // ---------- Lists: Memories, Profile, Routines, Skills, Bots, Dashboards, Webhooks ----------
    case "list_memories": {
      const memories = await client.call<{ source: [number]; chat: Uint8Array | null }[]>("ListMemories");
      const sources = ["user", "learned", "email", "slack"];
      return memories.map(memory => ({
        ...memory,
        source: sources[memory.source[0]],
        chat: memory.chat ? uuidText(memory.chat) : null,
      })) as T;
    }
    case "list_memory_scopes":
      return (await client.call("ListMemoryScopes", {})) as T;
    case "list_memory_graph":
      return (await client.call("ListMemoryGraph", {})) as T;
    case "list_memory_audit":
      return (await client.call("ListMemoryAudit", {})) as T;
    case "list_memory_reads":
      return (await client.call("ListMemoryReads", {})) as T;
    case "list_memory_improvements":
    case "cached_memory_improvements":
      return (await client.call("ListMemoryImprovements", {})) as T;
    case "start_memory_improvement":
      return (await client.call("StartMemoryImprovement", {
        ids: Array.isArray(args.ids) ? args.ids : [],
        sources: boolArg(args, "sources"),
      })) as T;
    case "pause_memory_improvement":
      return (await client.call("PauseMemoryImprovement", {
        id: strArg(args, "id"),
        paused: boolArg(args, "paused"),
      })) as T;
    case "undo_memory_improvement":
      return (await client.call("UndoMemoryImprovement", {
        id: strArg(args, "id"),
      })) as T;
    case "update_memory":
      return (await client.call("UpdateMemory", {
        id: strArg(args, "id"),
        content: strArg(args, "content"),
      })) as T;
    case "update_memory_relation":
      return (await client.call("UpdateMemoryRelation", {
        id: strArg(args, "id"),
        previous: strArg(args, "previous"),
        predicate: strArg(args, "predicate"),
      })) as T;
    case "delete_memory":
      return (await client.call("DeleteMemory", { id: strArg(args, "id") })) as T;
    case "merge_memory_entities":
      return (await client.call("MergeMemoryEntities", {
        source: strArg(args, "source"),
        target: strArg(args, "target"),
      })) as T;
    case "clear_memories":
      return (await client.call("ClearMemories", {})) as T;
    case "get_memory_backend":
      return (await client.call("GetMemoryBackend", {})) as T;
    case "set_memory_backend":
      return (await client.call("SetMemoryBackend", {
        backend: strArg(args, "backend"),
        honcho_base_url: typeof args.honcho_base_url === "string" ? args.honcho_base_url : null,
        honcho_workspace_prefix: typeof args.honcho_workspace_prefix === "string" ? args.honcho_workspace_prefix : null,
        honcho_save_messages: typeof args.honcho_save_messages === "boolean" ? args.honcho_save_messages : null,
        honcho_timeout_ms: typeof args.honcho_timeout_ms === "number" ? args.honcho_timeout_ms : null,
        honcho_max_cosine_distance: typeof args.honcho_max_cosine_distance === "number" ? args.honcho_max_cosine_distance : null,
        api_key: typeof args.api_key === "string" ? args.api_key : null,
        clear_api_key: boolArg(args, "clear_api_key"),
      })) as T;
    case "export_memories":
      return (await client.call("ExportMemories", {})) as T;
    case "save_memory_export": {
      const today = optStrArg(args, "today") ?? new Date().toISOString().slice(0, 10);
      const bundle = memoryExportSchema.parse(await client.call("ExportMemories", {}));
      const filename = exportFilename(today, bundle.backend);
      const contents = serializeMemoryExport(bundle);
      if (typeof document !== "undefined") {
        const blob = new Blob([contents], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = url;
        link.download = filename;
        document.body.append(link);
        link.click();
        link.remove();
        window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      }
      return {
        path: filename,
        backend: bundle.backend,
        count: bundle.memories.length,
      } as T;
    }
    case "import_memories":
      return (await client.call("ImportMemories", {
        memories: Array.isArray(args.memories) ? args.memories : [],
      })) as T;
    case "copy_memories_from_backend":
      return (await client.call("CopyMemoriesFromBackend", {
        source: strArg(args, "source"),
      })) as T;

    case "get_user_profile":
      return (await client.call("GetUserProfile", {})) as T;
    case "upsert_profile_entry":
      return (await client.call("UpsertProfileEntry", args)) as T;
    case "delete_profile_entry":
      return (await client.call("DeleteProfileEntry", { id: strArg(args, "id") })) as T;
    case "upsert_person_profile":
      return (await client.call("UpsertPersonProfile", args)) as T;
    case "delete_person_profile":
      return (await client.call("DeletePersonProfile", { id: strArg(args, "id") })) as T;
    case "curate_user_profile":
      return (await client.call("CurateUserProfile", {})) as T;

    case "list_crons":
      return (await client.call("ListCrons", {})) as T;
    case "create_cron":
      return (await client.call("CreateCron", {
        label: args.label, prompt: args.prompt, schedule: args.schedule,
        bot_id: args.botId, thread: args.thread,
      })) as T;
    case "update_cron":
      return (await client.call("UpdateCron", {
        id: args.id, label: args.label, schedule: args.schedule, enabled: args.enabled,
        bot_id: args.botId, clear_bot: args.clearBot ?? false, thread: args.thread,
      })) as T;
    case "delete_cron":
      return (await client.call("DeleteCron", { id: strArg(args, "id") })) as T;
    case "toggle_cron":
      return (await client.call("ToggleCron", { id: strArg(args, "id") })) as T;
    case "run_cron":
      return (await client.call("RunCron", { id: strArg(args, "id") })) as T;
    case "open_cron_chat":
      return (await client.call("OpenCronChat", { id: strArg(args, "id") })) as T;
    case "suggest_cron_name":
      return (await client.call("SuggestCronName", { id: strArg(args, "id") })) as T;

    case "update_skill":
      return (await client.call("UpdateSkill", args)) as T;
    case "delete_skill":
      return (await client.call("DeleteSkill", { id: strArg(args, "id") })) as T;
    case "undo_skill":
      return (await client.call("UndoSkill", { id: strArg(args, "id") })) as T;

    case "list_bots":
      return (await client.call("ListBots", {})) as T;
    case "create_bot":
    case "update_bot": {
      const fields = {
        name: args.name, description: args.description, instructions: args.instructions,
        model: args.model, apps: args.apps, builtin_tools: args.builtinTools,
        mcp_servers: args.mcpServers, avatar_color: args.avatarColor,
      };
      if (cmd === "create_bot") return (await client.call("CreateBot", fields)) as T;
      return (await client.call("UpdateBot", {
        ...fields, id: args.id, enabled: args.enabled, memory_edit: args.memoryEdit,
        clear_model: args.clearModel ?? false,
      })) as T;
    }
    case "delete_bot":
      return (await client.call("DeleteBot", { id: strArg(args, "id") })) as T;

    case "list_dashboards":
      return (await client.call("ListDashboards", {})) as T;
    case "get_dashboard":
      return (await client.call("GetDashboard", { id: strArg(args, "id") })) as T;
    case "delete_dashboard":
      return (await client.call("DeleteDashboard", { id: strArg(args, "id") })) as T;
    case "query_dashboard_data":
      return (await client.call("QueryDashboardData", {
        id: strArg(args, "id"),
        name: strArg(args, "name"),
      })) as T;
    case "stock_chart":
      return (await client.call("StockChart", { symbol: strArg(args, "symbol"), range: strArg(args, "range") })) as T;

    case "find_picture":
      return (await client.call("FindPicture", { title: strArg(args, "title"), url: strArg(args, "url") })) as T;
    case "distance_to":
      return (await client.call("DistanceTo", { latitude: args.latitude, longitude: args.longitude })) as T;

    case "query_dashboard_tool":
      return (await client.call("QueryDashboardTool", args)) as T;

    case "list_webhooks": {
      const state = await client.call<{ webhooks: { post?: unknown }[] }>("ListWebhooks", {});
      // A server from before posting to a chat says nothing of it.
      return { ...state, webhooks: state.webhooks.map(webhook => ({ ...webhook, post: webhook.post ?? null })) } as T;
    }
    case "create_webhook":
      return (await client.call("CreateWebhook", {
        name: strArg(args, "name"),
        custom_domain: optStrArg(args, "customDomain"),
        secret: optStrArg(args, "secret"),
        generate_secret: boolArg(args, "generateSecret"),
        prompt: optStrArg(args, "prompt"),
        chat_id: optStrArg(args, "chatId"),
        bot_id: optStrArg(args, "botId"),
        post: optStrArg(args, "post"),
      })) as T;
    case "update_webhook":
      return (await client.call("UpdateWebhook", {
        id: strArg(args, "id"),
        name: optStrArg(args, "name"),
        custom_domain: optStrArg(args, "customDomain"),
        clear_custom_domain: boolArg(args, "clearCustomDomain"),
        secret: optStrArg(args, "secret"),
        clear_secret: boolArg(args, "clearSecret"),
        prompt: optStrArg(args, "prompt"),
        clear_prompt: boolArg(args, "clearPrompt"),
        bot_id: optStrArg(args, "botId"),
        clear_bot: boolArg(args, "clearBot"),
        enabled: typeof args.enabled === "boolean" ? args.enabled : null,
        post: optStrArg(args, "post"),
        chat_id: optStrArg(args, "chatId"),
        clear_post: args.clearPost === true,
      })) as T;
    case "delete_webhook":
      return (await client.call("DeleteWebhook", { id: strArg(args, "id") })) as T;
    case "list_webhook_calls": {
      const page = await client.call<WireWebhookCalls>("ListWebhookCalls", { webhook: strArg(args, "id"), before: typeof args.before === "number" ? args.before : null });
      return { ...page, calls: page.calls.map(call => ({ ...call, at: call.at.secs_since_epoch * 1000, payload: call.payload ?? null })) } as T;
    }

    case "list_people":
      // A server from before people does not know the request: null, as the app answers.
      return await client.call<ServerPeople>("GetServerPeople", {}).then(peopleView, () => null) as T;
    case "invite_person": {
      const invite = await client.call<{ code: string }>("InviteMember", { name: strArg(args, "name") });
      const server = client.getServerId();
      return {
        link: `thingy://assistant?address=iroh:${server}&code=${invite.code}`,
        code: formatJoinCode(invite.code),
        qr_svg: await QRCode.toString(`thingy-pair:${server}:${invite.code}`, { type: "svg", margin: 1 }),
      } as T;
    }
    case "cancel_person_invite":
      return peopleView(await client.call<ServerPeople>("CancelMemberInvite", { id: strArg(args, "id") })) as T;
    case "remove_person":
      return peopleView(await client.call<ServerPeople>("RemoveMember", { id: strArg(args, "id") })) as T;
    case "delete_person_data":
      return peopleView(await client.call<ServerPeople>("DeleteMemberData", { id: strArg(args, "id") })) as T;
    case "share_use":
      return peopleView(await client.call<ServerPeople>("SetSharedUse", { shared_use: strArg(args, "sharedUse"), shared: boolArg(args, "shared") })) as T;

    case "list_listeners":
      // A server from before listeners does not know the request: null, as the app answers.
      return (await client.call("ListListeners", {}).catch(() => null)) as T;
    case "watch_listener":
      void watchListener(strArg(args, "id"), args.onEvent as WebChannel<WatchEvent>);
      return undefined as T;
    case "stop_watching_listener":
      stopWatching();
      return undefined as T;

    // ---------- Apps, MCP, Secrets, Grants, Alerts ----------
    case "list_apps":
      return (await client.call("ListApps", {})) as T;
    case "search_apps":
      return (await client.call("SearchApps", args)) as T;
    case "list_app_accounts":
      return (await client.call("ListAppAccounts", { slug: strArg(args, "slug") })) as T;
    case "connect_app":
      return (await client.call("ConnectApp", { slug: strArg(args, "slug") })) as T;
    case "disconnect_app":
      return (await client.call("DisconnectApp", { slug: strArg(args, "slug") })) as T;
    case "remove_app_account":
      return (await client.call("RemoveAppAccount", {
        slug: strArg(args, "slug"),
        id: strArg(args, "id"),
      })) as T;
    case "app_permissions":
      return (await client.call("GetAppPermissions", { slug: strArg(args, "slug") })) as T;
    case "set_app_permissions":
      return (await client.call("SetAppPermissions", args)) as T;
    case "list_mcp_servers":
      return (await client.call("ListMcpServers", {})) as T;
    case "add_mcp_server_with":
      return (await client.call("AddMcpServer", args)) as T;
    case "connect_mcp_server":
      return (await client.call("ConnectMcpServer", args)) as T;
    case "remove_mcp_server":
      return (await client.call("RemoveMcpServer", { id: strArg(args, "id") })) as T;
    case "rename_mcp_server":
      return (await client.call("RenameMcpServer", {
        id: strArg(args, "id"),
        name: strArg(args, "name"),
      })) as T;
    case "list_mcp_tools":
      return (await client.call("ListMcpTools", { id: strArg(args, "id") })) as T;
    case "set_mcp_tool":
      return (await client.call("SetMcpTool", args)) as T;
    case "set_mcp_computer":
      return (await client.call("SetMcpComputer", args)) as T;
    case "set_mcp_proxy":
      return (await client.call("SetMcpProxy", args)) as T;
    case "list_secrets":
      return (await client.call("ListSecrets", {})) as T;
    case "add_secret":
      return (await client.call("AddSecret", args)) as T;
    case "update_secret":
      return (await client.call("UpdateSecret", args)) as T;
    case "delete_secret":
      return (await client.call("DeleteSecret", { name: strArg(args, "name") })) as T;
    case "forget_secret_allow":
      return (await client.call("ForgetSecretAllow", {
        name: strArg(args, "name"),
        host: strArg(args, "host"),
      })) as T;
    case "list_grants":
      return (await client.call("ListGrants", {})) as T;
    case "revoke_grant":
      return (await client.call("RevokeGrant", { id: strArg(args, "id") })) as T;
    case "alerts_list":
      return (await client.call("ListAlerts", {})) as T;
    case "alerts_read":
      return (await client.call("ReadAlerts", args)) as T;
    case "alerts_dismiss":
      return (await client.call("DismissAlert", { id: strArg(args, "id") })) as T;

    // ---------- Settings & Models ----------
    case "settings":
      return {
        autostart: false,
        notice_voice: false,
        mac_access: false,
        privacy: false,
        background: false,
        show_avatar: false,
        speak_replies: false,
        voice_sounds: false,
        send_on_pause: false,
        pause_length: 1500,
      } as T;
    case "appearance":
      return appearanceState as T;
    case "set_appearance": {
      const change = readAppearance(args?.change);
      if (change) appearanceState = mergeAppearance(appearanceState, change);
      writeStoredJson(APPEARANCE_KEY, appearanceState);
      void webEmit("appearance", appearanceState);
      return appearanceState as T;
    }
    case "custom_instructions":
      return (await client.call("GetCustomInstructions", {})) as T;
    case "set_custom_instructions":
      return (await client.call("SetCustomInstructions", { text: strArg(args, "text") })) as T;
    case "provider_auth":
      return (await client.call("GetProviderAuth", {})) as T;
    case "connect_provider_auth":
      return (await connectProviderInBrowser(strArg(args, "provider"))) as T;
    case "disconnect_provider_auth":
      return (await client.call("DisconnectProviderAuth", { provider: strArg(args, "provider") })) as T;
    case "set_openrouter_chat":
      return (await client.call("SetOpenRouterChat", { allowed: boolArg(args, "allowed") })) as T;
    case "set_direct_chat":
      return (await client.call("SetDirectChat", { service: strArg(args, "service"), allowed: boolArg(args, "allowed") })) as T;
    case "set_provider_media":
      return (await client.call("SetProviderMedia", {
        service: optStrArg(args, "service"),
        kind: strArg(args, "kind"),
        allowed: boolArg(args, "allowed"),
      })) as T;
    case "owner_models":
      return (await client.call("GetOwnerModels", {})) as T;
    case "owner_model_choices":
      return (await client.call("ListOwnerModelChoices", {})) as T;
    case "set_owner_model":
      return (await client.call("SetOwnerModel", args)) as T;
    case "test_owner_model":
      return (await client.call("TestOwnerModel", args)) as T;
    case "set_job_thinking":
      return (await client.call("SetJobThinking", args)) as T;
    case "provider_routing":
      return (await client.call("GetProviderRouting", args)) as T;
    case "set_provider_routing":
      return (await client.call("SetProviderRouting", args)) as T;
    case "model_privacy":
      return (await client.call("GetModelPrivacy", {})) as T;
    case "set_model_privacy":
      return (await client.call("SetModelPrivacy", args)) as T;
    case "compaction_settings":
      return (await client.call("GetCompactionSettings", {})) as T;
    case "set_compaction_settings":
      return (await client.call("SetCompactionSettings", args)) as T;
    case "recall_sensitivity":
      return (await client.call("GetRecallSensitivity", {}).catch(() => null)) as T;
    case "set_recall_sensitivity":
      return (await client.call("SetRecallSensitivity", args)) as T;
    case "preview_memories":
      return (await client.call("PreviewMemories", { draft: strArg(args, "draft") }).catch(() => [])) as T;
    case "credits":
      return (await client.call("GetCredits", {})) as T;
    case "usage_details":
      return (await client.call("GetUsageDetails", args)) as T;
    case "context_usage":
      return (await client.call("GetContextUsage", { session_id: strArg(args, "session") })) as T;
    case "server_keys":
      return (await client.call("GetServerKeys", {})) as T;
    case "set_server_key":
      return (await client.call("SetServerKey", args)) as T;
    case "get_composio_integration":
      return (await client.call("GetComposioIntegration", {})) as T;
    case "set_composio_integration":
      return (await client.call("SetComposioIntegration", args)) as T;
    case "get_onepassword":
      return (await client.call("GetOnePassword", {})) as T;
    case "set_onepassword":
      return (await client.call("SetOnePassword", { token: optStrArg(args, "token") })) as T;
    case "refresh_onepassword":
      return (await client.call("RefreshOnePassword", {})) as T;
    case "get_kitesurf":
      return (await client.call("GetKitesurf", {})) as T;
    case "set_kitesurf":
      return (await client.call("SetKitesurf", { enabled: boolArg(args, "enabled") })) as T;
    case "firecrawl_integration":
      return (await client.call("GetFirecrawlIntegration", {})) as T;
    case "set_firecrawl_integration":
      return (await client.call("SetFirecrawlIntegration", args)) as T;
    case "voice_models":
      return (await client.call("GetVoiceModels", {})) as T;
    case "set_voice_model":
      return (await client.call("SetVoiceModel", args)) as T;
    case "embedding_settings":
      return (await client.call("GetEmbeddingSettings", {})) as T;
    case "routed_models":
      return (await client.call("ListRoutedModels", {})) as T;
    case "model_endpoints":
      return (await client.call("ListModelEndpoints", args)) as T;
    case "get_cloudflare":
      return (await client.call("GetCloudflare", {})) as T;
    case "stop_cloudflare":
      return (await client.call("StopCloudflare", {})) as T;
    case "restart_cloudflare":
      return (await client.call("RestartCloudflare", {})) as T;
    case "sign_out_cloudflare":
      return (await client.call("SignOutCloudflare", {})) as T;
    case "set_cloudflare_assistant":
      return (await client.call("SetCloudflareAssistant", args)) as T;
    case "set_public_url":
      return (await client.call("SetPublicUrl", { url: optStrArg(args, "url") })) as T;
    case "agent_metrics":
      return (await client.call("GetAgentMetrics", {})) as T;
    case "usage_breakdown":
      return (await client.call("GetUsageBreakdown", args)) as T;
    case "agent_log":
      return (await client.call("ListAgentLog", args)) as T;
    case "maker_icon":
      return (await client.call("GetMakerIcon", { vendor: strArg(args, "vendor") })) as T;

    // ---------- Browser Host & Desktop-only Shims ----------
    case "open_url": {
      const url = strArg(args, "url");
      if (url && typeof window !== "undefined") {
        window.open(url, "_blank", "noopener,noreferrer");
      }
      return undefined as T;
    }

    case "center_open": {
      pendingTarget = args.target ?? null;
      void webEmit("center-open", pendingTarget);
      return undefined as T;
    }

    case "center_pending": {
      const next = pendingTarget;
      pendingTarget = null;
      return next as T;
    }

    case "save_text": {
      const name = strArg(args, "name") || "snippet.txt";
      const text = strArg(args, "text");
      if (typeof document !== "undefined") {
        const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
        const href = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = href;
        link.download = name;
        link.click();
        URL.revokeObjectURL(href);
      }
      return name as T;
    }

    case "save_files_zip": {
      const { buildZipArchive, dataUrlToBytes, ensurePictureExtension, normalizeZipArchiveName } = await import("../chat/zip.ts");
      const archiveName = normalizeZipArchiveName(strArg(args, "name") || "photos.zip");
      const rawFiles = Array.isArray(args.files) ? args.files : [];
      const entries: { name: string; data: Uint8Array }[] = [];

      for (let i = 0; i < rawFiles.length; i++) {
        const raw = rawFiles[i];
        if (!raw || typeof raw !== "object") continue;
        const rec = raw as Record<string, unknown>;
        const id = typeof rec.id === "string" && rec.id.length > 0 ? rec.id : null;
        const rawName = typeof rec.name === "string" && rec.name.trim() ? rec.name.trim() : `photo-${i + 1}`;
        const mime = typeof rec.mime === "string" && rec.mime.length > 0 ? rec.mime : "image/png";
        const url = typeof rec.url === "string" && rec.url.length > 0 ? rec.url : null;

        if (id !== null) {
          const b64 = await fileData(id);
          const bin = atob(b64);
          const bytes = new Uint8Array(bin.length);
          for (let j = 0; j < bin.length; j++) bytes[j] = bin.charCodeAt(j);
          entries.push({ name: ensurePictureExtension(rawName, mime), data: bytes });
        } else if (url !== null) {
          const parsed = dataUrlToBytes(url);
          if (parsed) {
            entries.push({ name: ensurePictureExtension(rawName, parsed.mime), data: parsed.bytes });
          }
        }
      }

      if (entries.length === 0) {
        throw new Error("No pictures available to save.");
      }

      const zipBytes = buildZipArchive(entries);
      if (typeof document !== "undefined") {
        const blob = new Blob([zipBytes], { type: "application/zip" });
        const href = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = href;
        link.download = archiveName;
        link.click();
        setTimeout(() => URL.revokeObjectURL(href), 1000);
      }
      return archiveName as T;
    }

    case "zoom_level":
      return 1 as T;

    case "set_zoom_level":
      return numArg(args, "level", 1) as T;

    case "desktop_trace_enabled":
      return false as T;

    case "desktop_access":
      return { enabled: false, supported: false } as T;

    case "desktop_permissions":
      return { accessibility: false, screen: false, microphone: false, full_disk: false } as T;

    case "desktop_work":
      return null as T;

    case "log_webview":
    case "desktop_timings":
    case "desktop_ui_metrics":
    case "center_close_window":
    case "center_make_room":
    case "center_give_back_room":
    case "open_center":
    case "hide_bar":
    case "resize_bar":
    case "redraw_bar_shadow":
    case "quit":
      return undefined as T;

    case "center_palette_index":
    case "center_palette_refresh":
      return { chats: [], memories: [], routines: [] } as T;

    case "live_chats":
    case "live_engines":
      return [] as T;

    case "avatar_state":
    case "notice_card":
      return null as T;

    default:
      throw new Error(`Command ${cmd} is not supported in the browser yet.`);
  }
}

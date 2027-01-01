// Tauri's global API (`withGlobalTauri`), typed for the pages.
// Outside Tauri (browser mode), falls back to the msgpack WebSocket backend.
import { WebChannel, webEmit, webInvoke, webListen } from "../web/backend.ts";

/// A channel Rust streams events into, passed as an `invoke` argument.
export interface TauriChannel<T> {
  /// The callback Rust's messages go to.
  id: number;
  onmessage: (message: T) => void;
}

/// An event Rust emits to the webviews.
export interface TauriEvent<T> {
  payload: T;
}

export type WindowTheme = "light" | "dark";

interface TauriWindow {
  listen<T = unknown>(event: string, handler: (event: TauriEvent<T>) => void): Promise<() => void>;
  /// Null follows the system.
  setTheme(theme: WindowTheme | null): Promise<void>;
  theme(): Promise<WindowTheme | null>;
}

interface TauriGlobal {
  core: {
    invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T>;
    Channel: new <T = unknown>() => TauriChannel<T>;
  };
  event: {
    emit<T>(event: string, payload: T): Promise<void>;
    listen<T = unknown>(event: string, handler: (event: TauriEvent<T>) => void): Promise<() => void>;
  };
  webviewWindow: {
    /// Its `listen` hears only events sent to this window; `event.listen` hears them for every window.
    getCurrentWebviewWindow(): TauriWindow;
  };
}

/// What Rust's channel messages call: one with its index, then the end
/// with the count sent.
type ChannelCall = { message: unknown; index: number } | { end: true; index: number };

interface TauriInternals {
  transformCallback(callback: (call: ChannelCall) => void, once?: boolean): number;
  unregisterCallback(id: number): void;
}

declare global {
  interface Window {
    __TAURI__: TauriGlobal;
    __TAURI_INTERNALS__: TauriInternals;
  }
}

/// False in the web app.
export const IS_TAURI = typeof window !== "undefined" && typeof window.__TAURI__ !== "undefined";
const core = IS_TAURI
  ? window.__TAURI__.core
  : {
      invoke: webInvoke,
      Channel: WebChannel as unknown as new <T = unknown>() => TauriChannel<T>,
    };
export const { Channel } = core;

/// Sends a page's error to the app's log.
export function logError(message: string) {
  core.invoke("log_webview", { message }).catch(() => {});
}

/// Sends a diagnostic to the same local log, without marking it as an error.
export function logInfo(message: string) {
  core.invoke("log_webview", { message, info: true }).catch(() => {});
}

type Timing = { kind: "page"; name: string; ms: number; outcome: "ok" };
let timings: Timing[] = [];
let timingTimer: ReturnType<typeof setTimeout> | null = null;
function flushTimings() {
  if (timingTimer !== null) clearTimeout(timingTimer);
  timingTimer = null;
  if (!timings.length) return;
  const samples = timings;
  timings = [];
  core.invoke("desktop_timings", { samples }).catch(() => {});
}
/// Queues bounded timing samples, without recording page arguments or command inputs.
export function recordTiming(kind: Timing["kind"], name: string, ms: number) {
  if (!Number.isFinite(ms) || ms < 0 || ms > 600_000) return;
  timings.push({ kind, name, ms, outcome: "ok" });
  if (timings.length >= 200) flushTimings();
  else timingTimer ??= setTimeout(flushTimings, 5_000);
}
window.addEventListener("pagehide", flushTimings);
document.addEventListener("visibilitychange", () => { if (document.hidden) flushTimings(); });

/// How long a command may take unless its call says otherwise (#428).
const COMMAND_WAIT_MS = 120_000;
/// Commands that wait on the user (sign-ins, dialogs) or do long work
/// (reports, runs): no limit unless their call sets one.
const UNTIMED = new Set([
  "add_local_mcp_server", "add_mcp_server_with", "connect_app", "connect_cloudflare", "connect_mcp_server", "download_speech_language", "edit_image", "join_account", "link_offer", "phone_photos",
  "publish_on_cloudflare", "remove_cloudflare", "report_collect", "report_issue", "report_send", "rerun_prompt", "save_file", "save_files_zip", "save_picture", "send_prompt",
  "set_mcp_auth", "sign_in", "start_over",
]);

/// Calls a Rust command, logging it with its session when it fails. A command that has not answered within `within` ms (by default
/// `COMMAND_WAIT_MS`, none for `UNTIMED` ones or one that streams into a
/// channel) fails with a plain error, so a call that never returns cannot
/// hold the page.
let nextInvocation = 0;
let traceCommands = false;
void core.invoke<boolean>("desktop_trace_enabled").then(enabled => { traceCommands = enabled === true; }).catch(() => {});

export function invoke<T = unknown>(cmd: string, args?: Record<string, unknown>, within?: number): Promise<T> {
  const request = ++nextInvocation;
  const started = performance.now();
  const trace = (stage: string, outcome: string) => {
    if (traceCommands) logInfo(`command trace: ${JSON.stringify({ request, command: cmd, stage, outcome, ms: Math.round(performance.now() - started) })}`);
  };
  trace("requested", "pending");
  let timedOut = false;
  const streams = Object.values(args ?? {}).some(v => v instanceof Channel);
  const limit = within ?? (UNTIMED.has(cmd) || streams ? null : COMMAND_WAIT_MS);
  let timer: ReturnType<typeof setTimeout> | null = null;
  const call = core.invoke<T>(cmd, args);
  const limited = limit == null ? call : Promise.race([call, new Promise<never>((_, reject) => {
    timer = setTimeout(() => { timedOut = true; reject(`no answer in ${Math.round(limit / 1000)} s. Try again.`); }, limit);
  })]);
  return limited.then(value => {
    trace("returned", "ok");
    return value;
  }).finally(() => {
    if (timer !== null) clearTimeout(timer);
  }).catch((e: unknown) => {
    trace("returned", timedOut ? "timeout" : "error");
    const session = typeof args?.session === "string" ? ` (session ${args.session})` : "";
    logError(`${cmd} failed${session}: ${typeof e === "object" && e && !(e instanceof Error) ? JSON.stringify(e) : e}`);
    throw e;
  });
}

window.addEventListener("error", e => logError(e.error instanceof Error ? e.error.stack ?? String(e.error) : e.message));
window.addEventListener("unhandledrejection", e => logError(`unhandled rejection: ${e.reason instanceof Error ? e.reason.stack ?? e.reason : e.reason}`));
export const listen = IS_TAURI ? window.__TAURI__.event.listen : webListen;
export const emit = IS_TAURI ? window.__TAURI__.event.emit : webEmit;

/// Draws this window's title bar in `theme`, or as the system when null, and
/// answers what the window then is. A browser tab has none, and answers null.
export async function setWindowTheme(theme: WindowTheme | null): Promise<WindowTheme | null> {
  if (!IS_TAURI) return null;

  const current = window.__TAURI__.webviewWindow.getCurrentWebviewWindow();
  await current.setTheme(theme);
  return current.theme();
}

/// Calls `take` when the system turns this window light or dark.
export async function listenWindowTheme(take: (theme: WindowTheme) => void): Promise<void> {
  if (!IS_TAURI) return;

  await window.__TAURI__.webviewWindow.getCurrentWebviewWindow().listen("tauri://theme-changed", ({ payload }) => {
    if (payload === "light" || payload === "dark") take(payload);
  });
}


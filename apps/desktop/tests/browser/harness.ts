import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, isAbsolute, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Locator, type Page } from "@playwright/test";
import type { CenterTarget } from "../../src/center/pane.ts";

interface NativeCall { command: string; args: Record<string, unknown> }

interface NavigationHarness {
  open(target: CenterTarget): void;
  ready(): boolean;
  calls(): NativeCall[];
  respond(command: string, value: unknown): void;
  emit(name: string, payload: unknown): void;
  hold(command: string): void;
  holdNext(command: string): void;
  release(command: string): void;
  rejectOnce(command: string): void;
  /// Rejects every call of `command` with `error`, as Rust hands a failed command's text.
  rejectWith(command: string, error: string): void;
}
type NativeHandler = (event: { payload: unknown }) => void;
interface NativeBoundary {
  core: { invoke(command: string, args?: Record<string, unknown>): Promise<unknown>; Channel: new <T>() => { id: number; onmessage(message: T): void } };
  event: { emit(name: string, payload: unknown): Promise<void>; listen(name: string, handler: NativeHandler): Promise<() => void> };
  webviewWindow: { getCurrentWebviewWindow(): { listen(name: string, handler: NativeHandler): Promise<() => void>; setTheme(theme: string | null): Promise<void>; theme(): Promise<unknown> } };
}

declare global { interface Window { __navigation: NavigationHarness } }

/// WebKit reports viewport keys it does not know as console errors; the
/// window keeps `interactive-widget` for Android keyboards.
const knownWarnings = [/^Viewport argument key "interactive-widget" not recognized/];

/// Collects the page's uncaught errors and console errors, without known browser warnings.
export function pageErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.stack ?? error.message));
  page.on("console", message => {
    const text = message.text();
    if (message.type() === "error" && !knownWarnings.some(known => known.test(text))) errors.push(text);
  });
  return errors;
}

const DIST = fileURLToPath(new URL("../../dist/", import.meta.url));
const CONTENT_TYPES = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"], [".svg", "image/svg+xml"], [".woff2", "font/woff2"]]);

/// The built file at `url`, with `csp` as a page's policy.
async function builtFile(url: string, csp: string | null): Promise<{ status: number; body: Buffer; headers: Record<string, string> }> {
  const path = resolve(DIST, decodeURIComponent(new URL(url).pathname).replace(/^\/+/, "")), within = relative(DIST, path);
  if (within.startsWith("..") || isAbsolute(within)) return { status: 403, body: Buffer.alloc(0), headers: {} };

  const headers: Record<string, string> = { "Content-Type": CONTENT_TYPES.get(extname(path)) ?? "application/octet-stream" };
  if (csp && extname(path) === ".html") headers["Content-Security-Policy"] = csp;
  try { return { status: 200, body: await readFile(path), headers }; }
  catch { return { status: 404, body: Buffer.alloc(0), headers: {} }; }
}

/// Serves the built pages at `https://app.test/`, with `csp` as their policy.
export async function servePages(page: Page, csp: string | null = null): Promise<void> {
  await page.route("https://app.test/**", async route => { await route.fulfill(await builtFile(route.request().url(), csp)); });
}

/// Serves the built pages from this computer, for a page that loads an audio worklet: Playwright
/// does not answer a worklet's requests. Gives their origin and what stops it.
export async function serveLocally(csp: string | null = null): Promise<{ origin: string; stop(): void }> {
  const server = createServer((request, response) => {
    void builtFile(new URL(request.url ?? "/", "http://localhost").href, csp).then(({ status, body, headers }) => response.writeHead(status, headers).end(body));
  });
  await new Promise<void>(listening => { server.listen(0, "127.0.0.1", listening); });
  const address = server.address();
  if (address === null || typeof address === "string") throw new Error("the page server has no port");
  return { origin: `http://127.0.0.1:${address.port}`, stop() { server.closeAllConnections(); server.close(); } };
}

/// Opens the main window on a stubbed native side: a signed in app unless `responses` says otherwise.
/// Opens the window with `responses` for the native calls. The specs look at everything the
/// windows can show unless they ask for the simple look the app starts in. `csp` is the policy
/// the window's pages are served with, and `origin` where they are when not at `https://app.test`.
export async function openDesktop(page: Page, responses: Record<string, unknown> = {}, detail: "full" | "simple" = "full", csp: string | null = null, origin = "https://app.test"): Promise<void> {
  await servePages(page, csp);
  await page.addInitScript(installNativeBoundary, responses);
  await page.addInitScript(kept => { if (localStorage.getItem("thingy.detail") === null) localStorage.setItem("thingy.detail", kept); }, detail);
  await page.goto(`${origin}/center.html`);
  await page.waitForFunction(() => window.__navigation.ready());
}

/// Keeps the next call of `command` that streams open, for `runEvents` to send its events.
export async function captureRun(page: Page, command = "send_prompt"): Promise<void> {
  await page.evaluate(name => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === name && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "runEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(called, args);
    };
  }, command);
}

/// Waits for the call `captureRun` keeps, and returns what sends its events.
export async function runEvents(page: Page): Promise<(event: unknown) => Promise<void>> {
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "runEvent"))).toBe("function");
  return event => page.evaluate(value => Reflect.get(window, "runEvent")(value), event);
}

/// Sends `prompt` in a new chat and returns what sends its reply's events.
export async function startReply(page: Page, prompt: string): Promise<(event: unknown) => Promise<void>> {
  await captureRun(page);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill(prompt);
  await page.locator("#ask").press("Enter");
  return runEvents(page);
}

/// Opens Settings from the sidebar.
export async function openSettings(page: Page): Promise<Locator> {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  return page.getByRole("dialog", { name: "Settings" });
}

function installNativeBoundary(responses: Record<string, unknown>): void {
  const rejected = new Set<string>();
  const failing = new Map<string, string>();
  const held = new Set<string>();
  const heldOnce = new Set<string>();
  const releases = new Map<string, () => void>();
  const calls: NativeCall[] = [];
  const handlers = new Map<string, Set<NativeHandler>>();
  let pending: CenterTarget | null = null;
  let pendingReads = 0;
  const answers: Record<string, unknown> = {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
  };
  answers.list_sessions = [];
  answers.list_bots = [];
  Object.assign(answers, responses);
  const boundary: NativeBoundary = {
    core: {
      async invoke(command, args = {}) {
        calls.push({ command, args });
        if (held.has(command) || heldOnce.delete(command)) await new Promise<void>(resolve => { releases.set(command, resolve); });
        if (rejected.delete(command)) throw new Error("Requested test failure");
        const failure = failing.get(command);
        if (failure !== undefined) throw failure;
        if (command === "center_pending") { pendingReads++; const target = pending; pending = null; return target; }
        // An answer under `command:model` is for that model only, such as `model_endpoints:vendor/x`.
        const model = typeof args.model === "string" ? args.model : null;
        const keyed = model === null ? undefined : answers[`${command}:${model}`];
        return structuredClone(keyed ?? answers[command] ?? null);
      },
      Channel: class<T> { id = 0; onmessage(_message: T): void {} },
    },
    event: { async emit(name, payload) { window.__navigation.emit(name, payload); }, async listen(name, handler) {
      let registered = handlers.get(name);
      if (!registered) { registered = new Set(); handlers.set(name, registered); }
      registered.add(handler);
      return () => { registered.delete(handler); };
    } },
    webviewWindow: { getCurrentWebviewWindow: () => ({
      listen: (name, handler) => boundary.event.listen(name, handler),
      async setTheme(theme) { calls.push({ command: "window_set_theme", args: { theme } }); },
      async theme() { return answers.window_theme ?? null; },
    }) },
  };
  Object.defineProperty(window, "__TAURI__", { value: boundary });
  // The callbacks Rust's channel messages call; nothing here sends any.
  let nextCallback = 1;
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: { transformCallback: () => nextCallback++, unregisterCallback() {} } });
  const harness: NavigationHarness = {
    open(target) { pending = target; for (const handler of handlers.get("center-open") ?? []) handler({ payload: target }); },
    emit(name, payload) { for (const handler of handlers.get(name) ?? []) handler({ payload }); },
    rejectOnce(command) { rejected.add(command); },
    rejectWith(command, error) { failing.set(command, error); },
    hold(command) { held.add(command); },
    holdNext(command) { heldOnce.add(command); },
    release(command) { held.delete(command); releases.get(command)?.(); releases.delete(command); },
    calls: () => calls,
    respond(command, value) { answers[command] = value; },
    ready: () => pendingReads > 0 && handlers.has("center-open"),
  };
  Object.defineProperty(window, "__navigation", { value: harness });
}

const ANDROID = "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36";

/// The phones the app runs on. An unfolded one lists a mouse among its pointers, so it takes
/// the computer's layout, and only its finger and its user agent say that it is a phone.
export const PHONES = {
  "a phone": { userAgent: ANDROID, viewport: { width: 390, height: 780 }, hasTouch: true, isMobile: true },
  "an unfolded phone": { userAgent: ANDROID, viewport: { width: 750, height: 832 }, hasTouch: true, isMobile: false },
};

/// Sends `view` down the channel the last `browser_watch` gave the native side.
export async function browserSays(page: Page, view: Record<string, unknown>) {
  await page.evaluate(sent => {
    const call = window.__navigation.calls().filter(c => c.command === "browser_watch").at(-1);
    const channel = call?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no browser channel");
    channel.onmessage(sent);
  }, view);
}
const browserActs = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "browser_input").map(c => c.args.act as Record<string, unknown>));
export const actsOf = async (page: Page, ...kinds: string[]) => (await browserActs(page)).filter(act => kinds.includes(String(act.kind)));

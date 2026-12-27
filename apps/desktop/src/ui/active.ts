// Whether this window's page is on screen, and whether the bar's views are,
// which the command center draws in a pane it mounts and unmounts. Timers
// and previews stop while either is off. Rust says when a command center
// window hides, minimizes, is covered or goes to the background and when it
// shows again, and when the bar hides and shows: a hidden WKWebView may still
// call itself visible.
let windowHidden: boolean | null = null;
let paneOff = false;
const told = new Set<() => void>();

/// Native events and interaction take precedence over WebKit's visibility
/// and focus, which can both stay stale. Before either, use the page's state.
export const pageShown = () => windowHidden === null
  ? typeof document !== "undefined" && (!!document.hasFocus?.() || document.visibilityState === "visible")
  : !windowHidden;

/// Whether the bar's views show: the window does and, in the command
/// center, the pane is mounted.
export const paneShown = () => pageShown() && !paneOff;

/// Runs `fn` each time the window shows or hides, or with `pane` each
/// time `paneShown()` changes, until the returned function is called.
export function onShownChange(fn: (shown: boolean) => void, pane = false): () => void {
  const now = pane ? paneShown : pageShown;
  let was = now();
  const tell = () => {
    const is = now();
    if (is !== was) { was = is; fn(is); }
  };
  told.add(tell);

  return () => { told.delete(tell); };
}

const changed = () => { for (const fn of told) fn(); };

/// Waits for ambient views: telemetry, lists, badges, sync progress.
export const AMBIENT_MS = 1000;
const ambients = new Set<() => void>();

/// Runs `fn` at most once per `ms`, after the call that started the wait,
/// while the page shows and `when()` holds. Calls made while off screen mark
/// it dirty and it runs once when shown again. `run(true)` runs it now, for
/// approvals and the user's own actions.
export function ambient(fn: () => unknown, ms: number, when: () => boolean = () => true): (urgent?: boolean) => void {
  let dirty = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const shown = () => pageShown() && when();
  const go = () => {
    if (timer !== null) { clearTimeout(timer); timer = null; }
    dirty = false;
    try { void Promise.resolve(fn()).catch(error => console.warn("ambient:", error)); } catch (error) { console.warn("ambient:", error); }
  };
  const resume = () => { if (dirty && timer === null && shown()) timer = setTimeout(go, 0); };
  ambients.add(resume);
  told.add(resume);

  return (urgent = false) => {
    dirty = true;
    if (!shown()) return;

    if (urgent) { go(); return; }
    timer ??= setTimeout(go, ms);
  };
}

/// What `latest().run` gives a read that a newer one, or `cancel()`, replaced.
export const STALE: unique symbol = Symbol("stale");

/// Guards a read against stale responses: only the newest `run` gets its
/// answer or its error; older ones, and any pending at `cancel()`, get `STALE`.
export function latest() {
  let current = 0;

  return {
    async run<T>(read: Promise<T>): Promise<T | typeof STALE> {
      const mine = ++current;

      try {
        const value = await read;
        return mine === current ? value : STALE;
      } catch (error) {
        if (mine !== current) return STALE;
        throw error;
      }
    },
    cancel() { current++; },
  };
}

/// A route or tab changed: dirty ambient views that now show run once.
export function shownChanged() { for (const resume of ambients) resume(); }

/// The command center mounted or unmounted the pane.
export function setPaneShown(on: boolean) {
  if (paneOff !== on) return;
  paneOff = !on;
  changed();
}

function setHidden(hidden: boolean) {
  if (windowHidden === hidden) return;
  windowHidden = hidden;
  changed();
}

// Each goes only to its own window. Tests load the pure helpers that read
// this with no page, so it hooks in only where there is one.
if (typeof window !== "undefined") {
  // `event.listen` would also hear other windows hiding and pause this one.
  const own = window.__TAURI__?.webviewWindow?.getCurrentWebviewWindow();
  if (own) {
    for (const [name, hidden] of [["center-hidden", true], ["center-shown", false], ["bar-hidden", true], ["bar-shown", false]] as const) {
      void own.listen(name, () => setHidden(hidden));
    }
  }

  document.addEventListener("visibilitychange", changed);
  // Focus, a key or a click means the window is on screen.
  for (const name of ["focus", "keydown", "pointerdown"]) window.addEventListener?.(name, () => { setHidden(false); changed(); }, true);

  // Spinners stop while the window is hidden (style.css). Test pages may have no root.
  // They go on in the page's next frame, which WebKit draws only once it counts the page as
  // visible: one set going before that stays frozen on screen until it is drawn again.
  let resuming: number | null = null;
  const mark = () => {
    const root = document.documentElement;
    if (resuming !== null) { cancelAnimationFrame(resuming); resuming = null; }
    if (!pageShown()) { root?.toggleAttribute?.("data-hidden", true); return; }
    if (!root?.hasAttribute?.("data-hidden")) return;

    resuming = requestAnimationFrame(() => {
      resuming = null;
      root.removeAttribute("data-hidden");
    });
  };
  told.add(mark);
  mark();
}

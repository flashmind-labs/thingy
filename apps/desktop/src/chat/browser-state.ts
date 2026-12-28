// The browser panel's model: what the server's browser shows and who has it.

/// What the app tells the panel.
export type BrowserView =
  | { kind: "frame"; seq: number; jpeg: string; width: number; height: number }
  | { kind: "page"; url: string }
  | { kind: "control"; user: boolean }
  | { kind: "closed" }
  | { kind: "stuck" }
  | { kind: "dialog"; message: string | null }
  | { kind: "unavailable" }
  | { kind: "failed"; message: string };

/// What the panel sends, as `BrowserAct` in Rust.
export type BrowserAct =
  | { kind: "drawn"; seq: number }
  | { kind: "size"; width: number; height: number }
  | { kind: "take_over" }
  | { kind: "hand_back" }
  | { kind: "pointer_move"; x: number; y: number }
  | { kind: "pointer_down" | "pointer_up"; x: number; y: number; right: boolean; clicks: number }
  | { kind: "wheel"; x: number; y: number; dx: number; dy: number }
  | { kind: "key_down" | "key_up"; key: string; code: string; modifiers: number }
  | { kind: "text"; text: string }
  | { kind: "answer_dialog"; accept: boolean };

export type BrowserPhase =
  | { kind: "opening" }
  | { kind: "live" }
  | { kind: "closed" }
  /// It stopped responding, so the server closed it.
  | { kind: "stuck" }
  | { kind: "stopped"; message: string; again: boolean };

export interface BrowserPanel {
  phase: BrowserPhase;
  /// The address shown, "" before a page is.
  url: string;
  /// Whether the user has the browser; the assistant waits while they do.
  user: boolean;
  /// What the page asks in a box that blocks it, null without one.
  dialog: string | null;
}

export const OPENING: BrowserPanel = { phase: { kind: "opening" }, url: "", user: false, dialog: null };

/// The panel after `view`. A frame shows the page is live.
export function seen(panel: BrowserPanel, view: BrowserView): BrowserPanel {
  switch (view.kind) {
    case "frame": return panel.phase.kind === "live" ? panel : { ...panel, phase: { kind: "live" } };
    case "page": return { ...panel, url: view.url };
    case "control": return { ...panel, user: view.user };
    case "dialog": return { ...panel, dialog: view.message };
    case "closed":
    case "stuck": return { ...panel, phase: { kind: view.kind }, url: "", dialog: null };
    case "unavailable": return { ...OPENING, phase: { kind: "stopped", message: "Your server has no browser.", again: false } };
    case "failed": return { ...OPENING, phase: { kind: "stopped", message: view.message, again: true } };
  }
}

/// Pages under this width turn to their phone layouts, so a computer's narrow panel shows
/// them smaller. A phone wants those layouts.
const MIN_PAGE_WIDTH = 800, MIN_PHONE_PAGE_WIDTH = 320;

/// The page size for a panel `width` by `height`, in its own shape.
export function pageSize(width: number, height: number, phone: boolean): { width: number; height: number } {
  const page = Math.max(Math.round(width), phone ? MIN_PHONE_PAGE_WIDTH : MIN_PAGE_WIDTH);
  return { width: page, height: Math.round(height * page / width) };
}

/// What the user does with the page as a whole, as `PageAct` in Rust.
export type PageAct = "reload" | "reopen" | "close";

/// What the focus is in on the page, as `TypesInto` in Rust.
export type TypesInto = "nothing" | "text" | "password";

/// How a phone's keyboard changed its field from `before` to `after`: characters taken off
/// the end, then `text` added. It rewrites words as it guesses them, and says nothing of keys.
export function edits(before: string, after: string): { erased: number; text: string } {
  const old = [...before], now = [...after];
  let same = 0;
  while (same < old.length && same < now.length && old[same] === now[same]) same++;
  return { erased: old.length - same, text: now.slice(same).join("") };
}

/// How far up a page `full` high moves so that a tap at `y` stays above the keyboard,
/// with `visible` of it left to see.
export const liftFor = (y: number, full: number, visible: number) => Math.min(Math.max(y - visible * .6, 0), Math.max(full - visible, 0));

type Keys = Pick<KeyboardEvent, "key" | "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">;

/// Alt 1, Control 2, Shift 8. Command is Control on the server's Linux.
export const modifiers = (event: Keys) => (event.altKey ? 1 : 0) | (event.ctrlKey || event.metaKey ? 2 : 0) | (event.shiftKey ? 8 : 0);

/// Whether the page gets this key itself. Characters come as text, and a
/// paste as the text pasted.
export function sendsKey(event: Keys): boolean {
  if (["Shift", "Control", "Meta", "Alt", "Dead", "Process", "Unidentified"].includes(event.key)) return false;
  const command = event.ctrlKey || event.metaKey;
  return command ? event.key.toLowerCase() !== "v" : [...event.key].length > 1;
}

/// Whether a step of tool `name` uses the server's browser.
export const usesBrowser = (name: string) => name.startsWith("browser_");
export const BROWSER_SIGN_IN = "browser_sign_in";

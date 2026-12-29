import { keyHidden } from "../settings/subscription.ts";
import { commandKey, WINDOWS } from "./platform.ts";

export type WindowCommand =
  | { kind: "history"; forward: boolean }
  | { kind: "close" }
  | { kind: "archive" }
  | { kind: "new-window" }
  | { kind: "blocked" }
  | { kind: "palette" | "settings" | "shortcuts" }
  | { kind: "pane"; view: "memories" | "routines" | "skills" };

type WindowKeyEvent = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey">;

/** Resolve window commands in priority order; pane commands stay with the pane. */
export function windowCommand(event: WindowKeyEvent, subscribed: boolean, windows = WINDOWS): WindowCommand | null {
  if (!commandKey(event, windows)) return null;
  const key = event.key.toLowerCase();
  if ((key === "[" || key === "]") && !event.shiftKey) return { kind: "history", forward: key === "]" };
  if (key === "w") return { kind: event.shiftKey ? "archive" : "close" };
  if (key === "n" && event.shiftKey) return { kind: "new-window" };
  if (key !== "k" && keyHidden(key, subscribed)) return { kind: "blocked" };

  switch (key) {
    case "k": return { kind: "palette" };
    case ",": return { kind: "settings" };
    case "/": return { kind: "shortcuts" };
    case "m": return event.shiftKey ? null : { kind: "pane", view: "memories" };
    case "j": return { kind: "pane", view: "routines" };
    case "l": return { kind: "pane", view: "skills" };
    default: return null;
  }
}

/** Shortcuts the window owns, which the pane leaves to it. */
export function windowTakes(key: string): boolean {
  return ["k", ",", "/", "m", "j", "l"].includes(key.toLowerCase());
}

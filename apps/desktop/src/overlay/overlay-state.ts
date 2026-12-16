// The overlay while the assistant uses the Mac, with no page behind it: what the app says
// (`Work`), what the overlay shows, and which of its two windows a page is.

/// The ring window lets every click through; the strip holds the goal and Stop.
export type Part = "ring" | "strip";

/// A place in the ring window, in CSS pixels.
export interface Spot { x: number; y: number }

/// What the app sends on `desktop-work`.
export type Work =
  | { kind: "begin"; goal: string }
  | { kind: "point"; x: number; y: number }
  /// The user took over the mouse or keyboard: the work waits until they say "go on". A `begin` follows then.
  | { kind: "paused" }
  | { kind: "end" };

/// What the overlay shows. `pointed` counts the points, so each new one plays the ring again.
export type Shown =
  | { kind: "idle" }
  | { kind: "working"; goal: string; spot: Spot | null; pointed: number; paused: boolean };

/// What the avatar says while the work waits for the user, in live mode.
export const PAUSED_LINE = "Paused · say “go on” to continue";

/// What the strip says then: it has Continue, and a typed chat goes on with “go on” too.
export const STRIP_PAUSED_LINE = "Paused · say or type “go on”";

export const IDLE: Shown = { kind: "idle" };

/// The longest goal the strip shows whole.
const MAX_GOAL = 90;

/// The part a page draws, from its `?part=`: the strip unless it says ring.
export function partOf(search: string): Part {
  return new URLSearchParams(search).get("part") === "ring" ? "ring" : "strip";
}

/// `payload` as `Work`, or null when it is not one.
export function readWork(payload: unknown): Work | null {
  if (typeof payload !== "object" || payload === null || !("kind" in payload)) return null;

  switch (payload.kind) {
    case "begin": return "goal" in payload && typeof payload.goal === "string" ? { kind: "begin", goal: payload.goal } : null;
    case "point": return "x" in payload && "y" in payload && typeof payload.x === "number" && typeof payload.y === "number" && Number.isFinite(payload.x) && Number.isFinite(payload.y)
      ? { kind: "point", x: payload.x, y: payload.y } : null;
    case "paused": return { kind: "paused" };
    case "end": return { kind: "end" };
    default: return null;
  }
}

/// What the overlay shows after `work`. A point while idle is dropped: nothing is at work.
export function step(shown: Shown, work: Work): Shown {
  switch (work.kind) {
    case "begin": return shown.kind === "working" ? { ...shown, goal: work.goal, paused: false } : { kind: "working", goal: work.goal, spot: null, pointed: 0, paused: false };
    case "point": return shown.kind === "working" ? { ...shown, spot: { x: work.x, y: work.y }, pointed: shown.pointed + 1 } : shown;
    case "paused": return shown.kind === "working" ? { ...shown, paused: true } : shown;
    case "end": return IDLE;
  }
}

/// The goal on one line, cut when it runs long.
export function goalLine(goal: string): string {
  const line = goal.replace(/\s+/g, " ").trim();
  if (!line) return "something";
  return line.length > MAX_GOAL ? `${line.slice(0, MAX_GOAL - 1).trimEnd()}…` : line;
}

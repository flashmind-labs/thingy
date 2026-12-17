// The overlay while the assistant uses the Mac, with no page behind it: what the app says
// (`Work`), what the overlay shows, and which of its two windows a page is.

/// The ring window lets every click through; the strip holds the goal and Stop.
export type Part = "ring" | "strip";

/// A place in the ring window, in CSS pixels.
export interface Spot { x: number; y: number }

/// Where the assistant works: in front, or in the background in an app, named when known.
export type Place = { kind: "front" } | { kind: "background"; app: string | null };

export const FRONT: Place = { kind: "front" };

/// What the app sends on `desktop-work`.
export type Work =
  | { kind: "begin"; goal: string }
  /// Where the work is, sent after `begin` and whenever it moves to another app.
  | { kind: "place"; place: Place }
  | { kind: "point"; x: number; y: number }
  /// The user took over the mouse or keyboard: the work waits until they say "go on". A `begin` follows then.
  | { kind: "paused" }
  | { kind: "end" };

/// What the overlay shows. `pointed` counts the points, so each new one plays the ring again.
export type Shown =
  | { kind: "idle" }
  | { kind: "working"; goal: string; spot: Spot | null; pointed: number; paused: boolean; place: Place };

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
    case "place": {
      const place = "place" in payload ? readPlace(payload.place) : null;
      return place ? { kind: "place", place } : null;
    }
    default: return null;
  }
}

/// The place in a `place` event, `{ background, app }`, or null when it is not one.
export function readPlace(payload: unknown): Place | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  if (record.background === false) return FRONT;
  if (record.background !== true) return null;
  return { kind: "background", app: typeof record.app === "string" && record.app.trim() ? record.app.trim() : null };
}

/// How the strip and the pill say where the work is: nothing in front.
export function placeLine(place: Place): string | null {
  switch (place.kind) {
    case "front": return null;
    case "background": return place.app ? `In the background in ${place.app}` : "In the background";
  }
}

/// `text`, what Thingy does, with where it does it in front of it.
export function withPlace(text: string, place: Place): string {
  const line = placeLine(place);
  return line ? `${line} · ${text}` : text;
}

/// What the overlay shows after `work`. A point while idle is dropped: nothing is at work.
export function step(shown: Shown, work: Work): Shown {
  switch (work.kind) {
    case "begin": return shown.kind === "working" ? { ...shown, goal: work.goal, paused: false } : { kind: "working", goal: work.goal, spot: null, pointed: 0, paused: false, place: FRONT };
    case "place": return shown.kind === "working" ? { ...shown, place: work.place } : shown;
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

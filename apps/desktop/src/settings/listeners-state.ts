// Settings > Listeners: what the server says of each listener, and what its stream says live.
// The page only shows them. The assistant sets them up.

export type ListenerState = "off" | "routine_off" | "connecting" | "connected" | "retrying" | "needs_user" | "unknown";

export interface Listener {
  id: string;
  name: string;
  /// What it is and where it connects.
  source: string;
  /// Which messages start its routine.
  starts_for: string;
  /// Whether its stream can be watched.
  can_watch: boolean;
  routine_id: string;
  enabled: boolean;
  state: ListenerState;
  /// Why it is not connected, when the server says.
  why: string | null;
  /// How often it may start its routine in an hour, and how often it did in the last one.
  wakes_per_hour: number;
  wakes_used: number;
  /// Its events held back until it may start its routine again.
  waiting: number;
  last_event_at: number | null;
}

/// How a listener is doing, in words.
export function stateText(listener: Listener): string {
  const because = (text: string) => listener.why === null ? text : `${text}: ${listener.why}`;
  switch (listener.state) {
    case "off": return "Off";
    case "routine_off": return because("Paused");
    case "connecting": return "Connecting…";
    case "connected": return "Connected";
    case "retrying": return because("Reconnecting");
    case "needs_user": return because("Stopped");
    case "unknown": return "On";
  }
}

/// How often it started its routine this hour, and what waits for the next start.
export function wakesText(listener: Listener): string {
  const waits = listener.waiting === 0 ? "" : `, ${listener.waiting} ${listener.waiting === 1 ? "event waits" : "events wait"}`;
  return `${listener.wakes_used} of ${listener.wakes_per_hour} wakes this hour${waits}`;
}

/// What the server shows of a stream, live. One of these keys.
export type WatchEvent = { connected: object } | { message: { text: string } } | { ended: { why: string } };

/// A stream as it is watched.
export interface Watch {
  state: "connecting" | "listening" | "ended";
  why: string;
  count: number;
  /// The latest messages as sent, newest first, each with its number.
  messages: readonly { number: number; text: string }[];
}

export const NEW_WATCH: Watch = { state: "connecting", why: "", count: 0, messages: [] };
export const MAX_SHOWN = 50;

export function heard(watch: Watch, event: WatchEvent): Watch {
  if ("connected" in event) return { ...watch, state: "listening" };
  if ("ended" in event) return { ...watch, state: "ended", why: event.ended.why };

  const count = watch.count + 1;
  return { ...watch, state: "listening", count, messages: [{ number: count, text: event.message.text }, ...watch.messages].slice(0, MAX_SHOWN) };
}

export function watchText({ state, why, count }: Watch): string {
  const messages = count === 1 ? "1 message" : `${count} messages`;
  switch (state) {
    case "connecting": return "Connecting…";
    case "listening": return count === 0 ? "Connected. Waiting for the first message." : `Listening. ${messages}.`;
    case "ended": return `Stopped: ${why}. ${messages}.`;
  }
}

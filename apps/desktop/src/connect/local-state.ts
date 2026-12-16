// The server this app can run on this Mac, as Rust says (`local_server`, the
// `local-server` event), and what the connect screen and Settings say of it.
// Pure; local-view.tsx draws it.

/// Where the assistant runs: on a server the app connects to, or on this Mac.
export type ServerMode = "remote" | "this-mac";

export type StartStep = "database" | "server";

export type LocalStatus =
  | { state: "missing" }
  | { state: "stopped" }
  | { state: "needs-key" }
  | { state: "starting"; step: StartStep }
  | { state: "running" }
  | { state: "failed"; message: string; log: string[] };

export interface LocalView {
  /// Whether this build carries the server.
  available: boolean;
  mode: ServerMode;
  status: LocalStatus;
  /// Whether a model key is saved for it.
  hasKey: boolean;
}

/// The one line of copy about what local mode cannot do.
export const AWAKE_NOTE = "Routines and connected apps run only while this Mac is awake.";

const record = (value: unknown): Record<string, unknown> | null =>
  typeof value === "object" && value !== null ? value as Record<string, unknown> : null;

/// A status as Rust sent it, null when it is not one.
export function readLocalStatus(value: unknown): LocalStatus | null {
  const status = record(value);
  switch (status?.state) {
    case "missing": case "stopped": case "needs-key": case "running":
      return { state: status.state };
    case "starting":
      return status.step === "database" || status.step === "server" ? { state: "starting", step: status.step } : null;
    case "failed": {
      const { message, log } = status;
      if (typeof message !== "string" || !Array.isArray(log)) return null;
      return { state: "failed", message, log: log.filter((line): line is string => typeof line === "string") };
    }
    default:
      return null;
  }
}

/// What `local_server` answered, null when it is not that.
export function readLocalView(value: unknown): LocalView | null {
  const view = record(value);
  if (!view || typeof view.available !== "boolean" || typeof view.has_key !== "boolean") return null;
  const mode = view.mode === "remote" || view.mode === "this-mac" ? view.mode : null;
  const status = readLocalStatus(view.status);
  if (!mode || !status) return null;
  return { available: view.available, mode, status, hasKey: view.has_key };
}

/// The status as a dot and a few words.
export function statusLine(status: LocalStatus): { dot: "ok" | "off" | "bad" | "busy"; text: string } {
  switch (status.state) {
    case "missing": return { dot: "off", text: "Not in this build of Thingy" };
    case "stopped": return { dot: "off", text: "Stopped" };
    case "needs-key": return { dot: "bad", text: "Needs your OpenRouter key" };
    case "starting": return { dot: "busy", text: status.step === "database" ? "Starting the database…" : "Starting the server…" };
    case "running": return { dot: "ok", text: "Running on this Mac" };
    case "failed": return { dot: "bad", text: "Not running" };
  }
}

/// Whether a start is under way, so the buttons that start it wait.
export const isStarting = (status: LocalStatus) => status.state === "starting";

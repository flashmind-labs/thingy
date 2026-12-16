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

/// A key the server here can run without, by the name Rust gives it.
export type OptionalKey = "composio" | "firecrawl" | "elevenlabs";

export interface LocalView {
  /// Whether this build carries the server.
  available: boolean;
  mode: ServerMode;
  status: LocalStatus;
  /// Whether a model key is saved for it.
  hasKey: boolean;
  /// The optional keys saved for it.
  savedKeys: OptionalKey[];
}

export interface OptionalKeyInfo {
  key: OptionalKey;
  label: string;
  /// What the key turns on, in a few words.
  enables: string;
}

/// The optional keys, in the order Settings lists them.
export const OPTIONAL_KEYS: readonly OptionalKeyInfo[] = [
  { key: "composio", label: "Composio key", enables: "Connected apps, such as Gmail and Calendar." },
  { key: "firecrawl", label: "Firecrawl key", enables: "Web search and reading web pages." },
  { key: "elevenlabs", label: "ElevenLabs key", enables: "Live voice: hearing you as you talk." },
];

const isOptionalKey = (value: unknown): value is OptionalKey =>
  OPTIONAL_KEYS.some(info => info.key === value);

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
  if (!mode || !status || !Array.isArray(view.saved_keys)) return null;
  const savedKeys = view.saved_keys.filter(isOptionalKey);
  return { available: view.available, mode, status, hasKey: view.has_key, savedKeys };
}

/// An optional key's row: what its field says and which buttons it offers, given whether
/// the key is saved and what is typed in its field.
export function optionalKeyRow(saved: boolean, typed: string): { placeholder: string; canSave: boolean; canRemove: boolean } {
  const blank = typed.trim() === "";
  return { placeholder: saved ? "Saved in your Keychain" : "Not set", canSave: !blank, canRemove: saved && blank };
}

/// The connect screen's line about the optional keys.
export const OPTIONAL_KEYS_NOTE = "Keys for connected apps, web search and live voice are optional: add them later in Settings.";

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

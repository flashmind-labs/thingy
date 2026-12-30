/// Raw sync status reported by the desktop core (`chat_sync_status` / `chat-sync-status`).
export type SyncStatus =
  | { kind: "idle" }
  | { kind: "downloading"; percent: number }
  | { kind: "syncing" };

/// What the UI shows for chat sync across the sidebar, mobile top bar, and open chat.
export type SyncDisplay =
  | { kind: "idle" }
  | { kind: "downloading"; percent: number }
  | { kind: "syncing" }
  | { kind: "paused"; percent: number | null }
  | { kind: "done" };

/// Validates and narrows an unknown payload from the native bridge into `SyncStatus`.
export function parseSyncStatus(value: unknown): SyncStatus {
  if (!value || typeof value !== "object") return { kind: "idle" };
  const record = value as Record<string, unknown>;

  if (record.kind === "syncing") return { kind: "syncing" };

  if (record.kind === "downloading") {
    const raw = typeof record.percent === "number" && Number.isFinite(record.percent) ? record.percent : 0;
    const percent = Math.max(0, Math.min(100, Math.round(raw)));
    return { kind: "downloading", percent };
  }

  return { kind: "idle" };
}

export interface SyncLabel {
  kindClass: "" | "paused" | "done";
  text: string;
  percentText: string;
  title: string;
}

/// Human-readable label, optional percent, and tooltip for a non-idle `SyncDisplay`.
export function syncLabel(display: Exclude<SyncDisplay, { kind: "idle" }>): SyncLabel {
  switch (display.kind) {
    case "downloading": {
      const percentText = `${display.percent}%`;
      return { kindClass: "", text: "Downloading chats", percentText, title: `Downloading chats ${percentText}` };
    }
    case "syncing":
      return { kindClass: "", text: "Syncing chats", percentText: "", title: "Syncing chats" };
    case "paused": {
      const text = display.percent === null ? "Sync paused" : `Paused at ${display.percent}%`;
      return { kindClass: "paused", text, percentText: "", title: text };
    }
    case "done":
      return { kindClass: "done", text: "Up to date", percentText: "", title: "Up to date" };
  }
}

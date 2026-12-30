import { create, useStore } from "zustand";
import { latest, onShownChange, STALE } from "../ui/active.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { useDisconnectBar } from "../ui/server-connection.tsx";
import { chatModels } from "../chat/model.ts";
import { shell } from "./window-shell.tsx";
import { parseSyncStatus, syncLabel, type SyncDisplay, type SyncStatus } from "./sync-status-state.ts";

/// Catch-up sync stays hidden unless it takes longer than this.
const SYNC_SHOW_MS = 1000;
/// Confirmation after a visible sync finishes.
const DONE_HOLD_MS = 2000;
/// Circumference of the 16x16 ring (r = 6).
const RING_C = 2 * Math.PI * 6;

export const useSyncDisplay = create<SyncDisplay>(() => ({ kind: "idle" }));

let rawStatus: SyncStatus = { kind: "idle" };
let wasVisible = false;
let syncTimer: ReturnType<typeof setTimeout> | null = null;
let doneTimer: ReturnType<typeof setTimeout> | null = null;

function clearTimers() {
  if (syncTimer !== null) {
    clearTimeout(syncTimer);
    syncTimer = null;
  }

  if (doneTimer !== null) {
    clearTimeout(doneTimer);
    doneTimer = null;
  }
}

function activeDisplay(status: Exclude<SyncStatus, { kind: "idle" }>, disconnected: boolean): SyncDisplay {
  if (disconnected) {
    return { kind: "paused", percent: status.kind === "downloading" ? status.percent : null };
  }

  return status;
}

function applyRaw(next: SyncStatus) {
  rawStatus = next;
  const disconnected = useDisconnectBar.getState();

  if (next.kind === "downloading") {
    clearTimers();
    wasVisible = true;
    useSyncDisplay.setState(activeDisplay(next, disconnected));
    return;
  }

  if (next.kind === "syncing") {
    if (doneTimer !== null) {
      clearTimeout(doneTimer);
      doneTimer = null;
    }

    if (wasVisible) {
      useSyncDisplay.setState(activeDisplay(next, disconnected));
      return;
    }

    if (syncTimer === null) {
      syncTimer = setTimeout(() => {
        syncTimer = null;
        if (rawStatus.kind !== "syncing") return;
        wasVisible = true;
        useSyncDisplay.setState(activeDisplay(rawStatus, useDisconnectBar.getState()));
      }, SYNC_SHOW_MS);
    }

    return;
  }

  // Idle: show "Up to date" briefly only if the user actually saw sync running.
  if (syncTimer !== null) {
    clearTimeout(syncTimer);
    syncTimer = null;
  }

  if (!wasVisible) {
    if (doneTimer === null) useSyncDisplay.setState({ kind: "idle" });
    return;
  }

  wasVisible = false;
  useSyncDisplay.setState({ kind: "done" });
  if (doneTimer !== null) clearTimeout(doneTimer);
  doneTimer = setTimeout(() => {
    doneTimer = null;
    if (rawStatus.kind === "idle") useSyncDisplay.setState({ kind: "idle" });
  }, DONE_HOLD_MS);
}

/// Drops any shown sync status immediately (e.g. on sign-out or unlink).
export function resetChatSync() {
  clearTimers();
  rawStatus = { kind: "idle" };
  wasVisible = false;
  useSyncDisplay.setState({ kind: "idle" });
}

/// Follows `chat-sync-status` from the core and syncs with the disconnect bar.
export function followChatSync() {
  const snapshot = latest();

  async function read() {
    const value = await snapshot.run(invoke("chat_sync_status"));
    if (value !== STALE) applyRaw(parseSyncStatus(value));
  }

  void listen<unknown>("chat-sync-status", ({ payload }) => {
    snapshot.cancel();
    applyRaw(parseSyncStatus(payload));
  }).then(read).catch(console.warn);

  onShownChange(shown => { if (shown) void read().catch(console.warn); });

  useDisconnectBar.subscribe(disconnected => {
    if (rawStatus.kind === "idle") return;
    if (wasVisible) useSyncDisplay.setState(activeDisplay(rawStatus, disconnected));
  });
}

function SyncGlyph({ display }: { display: Exclude<SyncDisplay, { kind: "idle" }> }) {
  return (
    <span className="g">
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        {display.kind === "downloading" && (
          <>
            <circle className="track" cx="8" cy="8" r="6" />
            <circle
              className="arc-p"
              cx="8"
              cy="8"
              r="6"
              transform="rotate(-90 8 8)"
              strokeDasharray={RING_C}
              strokeDashoffset={RING_C * (1 - display.percent / 100)}
            />
          </>
        )}
        {display.kind === "syncing" && (
          <>
            <circle className="track" cx="8" cy="8" r="6" />
            <path className="arc-p spin" d="M8 2a6 6 0 0 1 6 6" />
          </>
        )}
        {display.kind === "done" && <path d="M3.5 8.5l3 3 6-7" />}
        {display.kind === "paused" && <path d="M6 4.5v7M10 4.5v7" />}
      </svg>
    </span>
  );
}

/// Status row placed at the top of the sidebar's Chats group.
export function SyncSidebarRow() {
  const display = useSyncDisplay();
  if (display.kind === "idle") return null;
  const label = syncLabel(display);
  const cls = `sy sy-row${label.kindClass ? ` ${label.kindClass}` : ""}`;

  return (
    <div className={cls} role="status" title={label.title} aria-label={label.title}>
      <SyncGlyph display={display} />
      <span className="tx">{label.text}</span>
      {label.percentText && <span className="pc">{label.percentText}</span>}
    </div>
  );
}

/// Top-bar pill shown on mobile / narrow drawer viewports while syncing or finishing.
export function SyncTopPill() {
  const display = useSyncDisplay();
  const session = useStore(chatModels, chat => chat.session);
  const away = useStore(shell, s => s.away);

  if (display.kind === "idle" || display.kind === "paused") return null;

  const label = syncLabel(display);
  const compact = session !== null || away;
  const cls = `sy sy-pill${compact ? " icon beside" : ""}${label.kindClass ? ` ${label.kindClass}` : ""}`;

  return (
    <div className={cls} role="status" title={label.title} aria-label={label.title}>
      <SyncGlyph display={display} />
      {!compact && <span className="tx">{label.text}</span>}
      {!compact && label.percentText && <span className="pc">{label.percentText}</span>}
    </div>
  );
}

/// Placeholder lines at the bottom of an open chat while newer messages are syncing.
export function SyncChatTail({ session, hasTurns, locked }: { session: string | null; hasTurns: boolean; locked: boolean }) {
  const display = useSyncDisplay();
  if (session === null || !hasTurns || locked) return null;
  if (display.kind !== "syncing" && display.kind !== "downloading") return null;

  return (
    <div className="sy-new" role="status">
      <i aria-hidden="true" />
      <i aria-hidden="true" />
      <div className="sy">Getting new messages</div>
    </div>
  );
}

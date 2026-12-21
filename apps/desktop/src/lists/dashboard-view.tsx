// Full-pane view for a persistent OpenUI dashboard with a collapsible linked-chat drawer.
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { OpenUiBlock } from "../ui/openui.tsx";
import { Spinner } from "../ui/kit.tsx";
import type { Dashboard, DashboardChatTurn } from "./dashboards-state.ts";

export interface DashboardViewProps {
  dashboard: Dashboard | null;
  loading: boolean;
  error: string | null;
  drawerOpen: boolean;
  drawerBusy: boolean;
  drawerStatus: string | null;
  drawerTurns: readonly DashboardChatTurn[];
  onToggleDrawer(): void;
  onAction(text: string): void;
  onSend(text: string): void;
  onOpenChat(chatId: string): void;
}

export function DashboardView({
  dashboard,
  loading,
  error,
  drawerOpen,
  drawerBusy,
  drawerStatus,
  drawerTurns,
  onToggleDrawer,
  onAction,
  onSend,
  onOpenChat,
}: DashboardViewProps) {
  const [draft, setDraft] = useState("");
  const transcriptRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = transcriptRef.current;
    if (el && drawerOpen) el.scrollTop = el.scrollHeight;
  }, [drawerOpen, drawerTurns, drawerStatus]);

  if (loading && !dashboard) {
    return (
      <div className="dash-page">
        <div className="dash-state"><Spinner dot /> Loading dashboard</div>
      </div>
    );
  }

  if (error && !dashboard) {
    return (
      <div className="dash-page">
        <div className="dash-state err">{error}</div>
      </div>
    );
  }

  if (!dashboard) {
    return (
      <div className="dash-page">
        <div className="dash-state">Dashboard not found</div>
      </div>
    );
  }

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    const text = draft.trim();
    if (!text || drawerBusy) return;
    setDraft("");
    onSend(text);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      submit();
    }
  };

  const linkedChatId = dashboard.chat_id;

  return (
    <div className="dash-page" data-dashboard-id={dashboard.id}>
      <div className="dash-canvas">
        <OpenUiBlock
          key={`${dashboard.id}:${dashboard.updated_at}`}
          source={dashboard.source}
          streaming={false}
          onAction={onAction}
        />
      </div>

      <section className={`dash-drawer${drawerOpen ? " open" : ""}`} aria-label="Dashboard chat">
        <div className="dash-drawer-bar">
          <button
            type="button"
            className="dash-drawer-toggle"
            aria-expanded={drawerOpen}
            onClick={onToggleDrawer}
          >
            <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
              <path d={drawerOpen ? "M3.5 6.5 8 11l4.5-4.5" : "M3.5 9.5 8 5l4.5 4.5"} strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            <span>{drawerOpen ? "Hide chat" : "Chat"}</span>
            {drawerBusy && <span className="dash-status"><Spinner dot /> {drawerStatus ?? "Updating…"}</span>}
          </button>
          {linkedChatId && (
            <button
              type="button"
              className="dbtn quiet small"
              onClick={() => onOpenChat(linkedChatId)}
            >
              Open full chat
            </button>
          )}
        </div>

        {drawerOpen && (
          <div className="dash-transcript" ref={transcriptRef}>
            {drawerTurns.length === 0 && !drawerBusy ? (
              <div className="dash-transcript-empty">
                Ask to filter, add data, or redesign this dashboard in place.
              </div>
            ) : (
              drawerTurns.map(turn => (
                <div key={turn.id} className={`dash-msg ${turn.role}`}>
                  <span className="dash-msg-role">{turn.role === "user" ? "You" : "Thingy"}</span>
                  <div className="dash-msg-text">{turn.text}</div>
                </div>
              ))
            )}
            {drawerBusy && drawerStatus && (
              <div className="dash-msg status"><Spinner dot /> {drawerStatus}</div>
            )}
          </div>
        )}

        <form className="dash-compose" onSubmit={submit}>
          <input
            type="text"
            className="dash-input"
            value={draft}
            placeholder="Ask Thingy to update this dashboard…"
            aria-label="Ask Thingy to update this dashboard"
            disabled={drawerBusy}
            onChange={event => setDraft(event.currentTarget.value)}
            onKeyDown={onKeyDown}
          />
          <button type="submit" className="dbtn pri small" disabled={drawerBusy || !draft.trim()}>
            {drawerBusy ? "Working…" : "Send"}
          </button>
        </form>
      </section>
    </div>
  );
}

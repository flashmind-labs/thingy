// Full-pane view for a persistent dashboard with a docked linked-chat drawer
// reusing Thingy's native ChatComposer.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { OpenUiBlock } from "../ui/openui.tsx";
import { Spinner } from "../ui/kit.tsx";
import { RETURN_SENDS } from "../ui/platform.ts";
import { drawnHtml, type TextOrigin } from "../share/other-text.ts";
import { ChatComposer } from "../chat/composer-view.tsx";
import { PANE } from "../bar/core.ts";
import { yesOf } from "./dashboard-yes.ts";
import { DashboardPage } from "./dashboard-page.tsx";
import type { Dashboard, DashboardChatTurn } from "./dashboards-state.ts";

export interface DashboardViewProps {
  dashboard: Dashboard | null;
  /// Counts the times the user asked for a fresh page.
  reloads: number;
  loading: boolean;
  error: string | null;
  drawerOpen: boolean;
  drawerBusy: boolean;
  drawerStatus: string | null;
  drawerTurns: readonly DashboardChatTurn[];
  onToggleDrawer(): void;
  onAction(text: string): void;
  onSend(text: string): void;
  onStop(): void;
  onOpenChat(chatId: string): void;
}

function DrawerReply({ html, origin }: { html: string; origin: TextOrigin }) {
  const safe = useMemo(() => drawnHtml(html, origin), [html, origin]);
  return <div className="dreplytext dash-reply" dangerouslySetInnerHTML={{ __html: safe }} />;
}

export function DashboardView({
  dashboard,
  reloads,
  loading,
  error,
  drawerOpen,
  drawerBusy,
  drawerStatus,
  drawerTurns,
  onToggleDrawer,
  onAction,
  onSend,
  onStop,
  onOpenChat,
}: DashboardViewProps) {
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const transcriptRef = useRef<HTMLDivElement | null>(null);
  const id = dashboard?.id ?? null, yes = useMemo(() => id === null ? null : yesOf(id), [id]);

  useEffect(() => {
    const el = transcriptRef.current;
    if (el && drawerOpen) el.scrollTop = el.scrollHeight;
  }, [drawerOpen, drawerTurns, drawerStatus]);

  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 120)}px`;
  }, [draft]);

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

  const submit = () => {
    const text = draft.trim();
    if (!text || drawerBusy) return;
    setDraft("");
    onSend(text);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && RETURN_SENDS) {
      event.preventDefault();
      submit();
    }
  };

  const linkedChatId = dashboard.chat_id;
  const count = drawerTurns.length;

  return (
    <div className="dash-page" data-dashboard-id={dashboard.id}>
      {dashboard.format === "html" ? (
        <DashboardPage key={`${dashboard.id}:${dashboard.updated_at}:${reloads}`} dashboard={dashboard} />
      ) : (
        <div className="dash-canvas">
          <OpenUiBlock
            held={false}
            kept={yes}
            key={`${dashboard.id}:${dashboard.updated_at}`}
            source={dashboard.source}
            streaming={false}
            onAction={onAction}
          />
        </div>
      )}

      <section className={`dash-dock${drawerOpen ? " open" : ""}`} aria-label="Dashboard chat">
        <div className="dash-dock-in">
          <div className="dash-dock-bar">
            <button
              type="button"
              className="dash-dock-toggle"
              aria-expanded={drawerOpen}
              onClick={onToggleDrawer}
            >
              <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
                <path d={drawerOpen ? "M3.5 6.5 8 11l4.5-4.5" : "M3.5 9.5 8 5l4.5 4.5"} strokeLinecap="round" strokeLinejoin="round" />
              </svg>
              <span>{drawerOpen ? "Hide chat" : count > 0 ? `Chat (${count})` : "Chat"}</span>
            </button>

            {!drawerOpen && drawerBusy && drawerStatus && (
              <span className="dash-status"><Spinner dot /> {drawerStatus}</span>
            )}

            {linkedChatId && (
              <button
                type="button"
                className="dash-dock-link"
                onClick={() => onOpenChat(linkedChatId)}
              >
                Open full chat
              </button>
            )}
          </div>

          {drawerOpen && (
            <div className="dash-sheet">
              <div className="dash-transcript" ref={transcriptRef}>
                {drawerTurns.length === 0 && !drawerBusy ? (
                  <div className="dash-transcript-empty">
                    Ask to filter, add data, or redesign this dashboard in place.
                  </div>
                ) : (
                  drawerTurns.map(turn =>
                    turn.role === "user" ? (
                      <div key={turn.id} className="ask dash-ask">{turn.text}</div>
                    ) : (
                      <DrawerReply key={turn.id} html={turn.html} origin={turn.origin} />
                    ),
                  )
                )}
                {drawerBusy && drawerStatus && (
                  <div className="dash-live"><Spinner dot /> {drawerStatus}</div>
                )}
              </div>
            </div>
          )}

          <ChatComposer
            running={drawerBusy}
            placeholder="Ask Thingy to update this dashboard…"
            ariaLabel="Ask Thingy to update this dashboard"
            showThinking={PANE}
            textareaRef={inputRef}
            value={draft}
            onChange={setDraft}
            onKeyDown={onKeyDown}
            sendDisabled={!draft.trim()}
            onSend={submit}
            onStop={onStop}
          />
        </div>
      </section>
    </div>
  );
}

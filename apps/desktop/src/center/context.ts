import { createElement } from "react";
import { placeWindowParts } from "./window-root.ts";
import { ContextView } from "./context-view.tsx";
// The gauge after the header's title: how much of the open chat's context
// window is left. It reads again on chat switch and after each turn, and
// hides when the chat is new or the server cannot say.
import { pane } from "../bar/pane.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { ambient } from "../ui/active.ts";
import { AFTER_TURN_MS, gauge, HIDDEN, type ContextUsage, type Gauge } from "./context-state.ts";

/// Draws the header's context gauge and keeps it on the open chat.
export function mountContext() {
  let session: string | null = null;
  let shown: Gauge = HIDDEN;
  /// Counts reads, so one that comes back after a chat switch is dropped.
  let reads = 0;

  const draw = () => placeWindowParts({ context: shown.kind === "shown" ? createElement(ContextView, { shown }) : null });

  const load = async () => {
    const read = ++reads, id = session;
    let next: ContextUsage | null = null;

    if (id !== null) {
      try {
        next = await invoke<ContextUsage | null>("context_usage", { id });
      } catch (e) {
        console.warn("reading the chat's context:", e);
      }
    }

    if (read !== reads) return;
    shown = gauge(next);
    draw();
  };

  const follow = (now: { view: string; session: string | null }) => {
    const next = now.view === "chat" ? now.session : null;
    if (next === session) return;
    session = next;
    // The last chat's gauge goes at once; the new one shows once read.
    shown = HIDDEN;
    draw();
    void load();
  };

  pane.onChange(follow);
  // A finished turn changes its chat.
  const afterTurn = ambient(load, AFTER_TURN_MS);
  listen<string>("sessions-changed", e => { if (!e.payload || e.payload === session) afterTurn(); });
  listen("reconnected", () => void load());
  follow(pane.current());
}

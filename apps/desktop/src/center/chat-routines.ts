// The pill in the chat header showing routines attached to the open chat,
// with a popover to run, pause/resume, edit or delete them.
import { createElement } from "react";
import { pane } from "../bar/pane.ts";
import type { Cron } from "../lists/routines.ts";
import { ambient } from "../ui/active.ts";
import { pushLayer } from "../ui/escape.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { go } from "./views.ts";
import { placeWindowParts } from "./window-root.ts";
import { windowHost } from "./window-shell.tsx";
import { AFTER_TURN_MS, pillForRoutines, routinesForChat } from "./chat-routines-state.ts";
import { ChatRoutinesView, type ChatRoutineAction } from "./chat-routines-view.tsx";

/// Draws the chat header's routine pill and keeps it synced with the open chat.
export function mountChatRoutines() {
  let session: string | null = null;
  let routines: Cron[] = [];
  let running: string[] = [];
  let open = false;
  let busyId: string | null = null;
  let confirmId: string | null = null;
  let error = "";
  /// Counts reads so an older response arriving after a chat switch is dropped.
  let reads = 0;
  let leave: (() => void) | null = null;

  const draw = () => {
    const pill = pillForRoutines(routines);
    if (pill.kind === "hidden") {
      open = false;
      confirmId = null;
    }

    if (open && !leave) leave = pushLayer(() => toggle(false));
    if (!open && leave) { leave(); leave = null; }

    placeWindowParts({
      routines: pill.kind === "shown"
        ? createElement(ChatRoutinesView, { pill, routines, open, busyId, running, confirmId, error, toggle: () => toggle(!open), act })
        : null,
    });
  };

  const load = async () => {
    const read = ++reads, id = session;
    let next: Cron[] = [];

    if (id !== null) {
      try {
        const [list, runs] = await Promise.all([invoke<Cron[]>("list_crons"), pane.activeRuns()]);
        if (read !== reads) return;
        running = runs;
        const normalized = list.map(c => ({ ...c, chat_id: c.chat_id ?? null }));
        next = routinesForChat(normalized, id);
      } catch (e) {
        console.warn("reading chat routines:", e);
      }
    }

    if (read !== reads) return;
    routines = next;
    draw();
  };

  const toggle = (to: boolean) => {
    open = to;
    if (!open) {
      confirmId = null;
      error = "";
    }

    draw();
    if (open) void load();
  };

  const act = (action: ChatRoutineAction, routine: Cron) => {
    if (action === "delete") {
      confirmId = routine.id;
      error = "";
      return draw();
    }

    if (action === "cancel-delete") {
      confirmId = null;
      return draw();
    }

    if (action === "edit") {
      const returnSession = session;
      toggle(false);
      pane.editRoutine(routine, () => {
        if (returnSession) go({ chat: { session: returnSession } });
        void load();
      });
      return;
    }

    void runAction(action, routine);
  };

  const runAction = async (action: "run" | "toggle" | "confirm-delete", routine: Cron) => {
    if (busyId !== null) return;
    busyId = routine.id;
    error = "";
    draw();

    try {
      if (action === "toggle") {
        const enabled = await invoke<boolean>("toggle_cron", { id: routine.id });
        routines = routines.map(r => (r.id === routine.id ? { ...r, enabled } : r));
        void load();
      } else if (action === "confirm-delete") {
        await invoke("delete_cron", { id: routine.id });
        routines = routines.filter(r => r.id !== routine.id);
        confirmId = null;
      } else {
        const target = await invoke<string>("run_cron", { id: routine.id });
        toggle(false);
        if (target === session) void pane.watchRun(target, routine.label);
        void load();
      }
    } catch (e) {
      error = String(e);
    } finally {
      busyId = null;
      draw();
    }
  };

  const follow = (now: { view: string; session: string | null }) => {
    const next = now.view === "chat" ? now.session : null;
    if (next === session) return;
    session = next;
    routines = [];
    running = [];
    open = false;
    confirmId = null;
    error = "";
    draw();
    void load();
  };

  document.addEventListener("click", e => {
    if (open && !e.composedPath().includes(windowHost("routines"))) toggle(false);
  });

  pane.onChange(follow);
  const afterTurn = ambient(load, AFTER_TURN_MS);
  listen<string>("sessions-changed", e => { if (!e.payload || e.payload === session) afterTurn(); });
  for (const name of ["link-state", "reconnected"]) listen(name, () => void load());
  follow(pane.current());
}

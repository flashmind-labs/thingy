import { createElement } from "react";
import { placeWindowParts } from "./window-root.ts";
import { windowHost } from "./window-shell.tsx";
import { CreditsView } from "./credits-view.tsx";
// The pill left of the bell: what is left of the assistant's OpenRouter
// credits, as Beep shows it. It reads again after each turn, every few
// minutes and when opened, and hides whenever there is no balance to show.
import { invoke, listen } from "../ui/tauri.ts";
import { ambient } from "../ui/active.ts";
import { pushLayer } from "../ui/escape.ts";
import { AFTER_TURN_MS, balance, HIDDEN, REFRESH_MS, type Balance, type Credits } from "./credits-state.ts";

/// Draws the header's balance pill and keeps it current.
export function mountCredits() {
  let shown: Balance = HIDDEN;
  let at = 0;
  let open = false;
  let leave: (() => void) | null = null;

  const draw = () => {
    if (shown.kind === "hidden") open = false;
    if (open && !leave) leave = pushLayer(() => toggle(false));
    if (!open && leave) { leave(); leave = null; }
    placeWindowParts({ credits: shown.kind === "shown" ? createElement(CreditsView, { shown, open, at, toggle: () => toggle(!open) }) : null });
  };

  const load = async () => {
    let next: Credits | null;

    try {
      next = await invoke<Credits | null>("credits");
    } catch (e) {
      console.warn("reading OpenRouter credits:", e);
      next = null;
    }

    shown = balance(next);
    at = Date.now();
    draw();
  };

  const toggle = (to: boolean) => {
    open = to;
    draw();
    if (open) void load();
  };

  document.addEventListener("click", e => { if (open && !e.composedPath().includes(windowHost("credits"))) toggle(false); });
  // A finished turn changes its chat; the pill follows a few seconds later.
  const afterTurn = ambient(load, AFTER_TURN_MS);
  listen("sessions-changed", () => afterTurn());
  for (const name of ["link-state", "reconnected"]) listen(name, () => void load());
  setInterval(() => afterTurn(), REFRESH_MS);
  void load();
}

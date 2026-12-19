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
import { pane } from "../bar/pane.ts";
import { AFTER_TURN_MS, balance, CREDITS_PAGE, HIDDEN, REFRESH_MS, usageSections, type Balance, type Credits, type UsageDetails, type UsageSection } from "./credits-state.ts";

/// Draws the header's balance pill and keeps it current.
export function mountCredits() {
  let shown: Balance = HIDDEN;
  let at = 0;
  let open = false;
  /// What the account and the open chat spent; empty from an old server.
  let sections: UsageSection[] = [];
  /// Counts reads, so one that comes back after a later one is dropped.
  let reads = 0;
  let leave: (() => void) | null = null;

  const draw = () => {
    if (shown.kind === "hidden") open = false;
    if (open && !leave) leave = pushLayer(() => toggle(false));
    if (!open && leave) { leave(); leave = null; }
    placeWindowParts({ credits: shown.kind === "shown" ? createElement(CreditsView, { shown, open, at, sections, toggle: () => toggle(!open), openCredits }) : null });
  };

  const load = async () => {
    const read = ++reads;
    const now = pane.current();
    const session = now.view === "chat" ? now.session : null;
    const [next, details] = await Promise.all([
      invoke<Credits | null>("credits").catch((e: unknown) => { console.warn("reading OpenRouter credits:", e); return null; }),
      invoke<UsageDetails | null>("usage_details", { session }).catch((e: unknown) => { console.warn("reading usage:", e); return null; }),
    ]);

    if (read !== reads) return;
    shown = balance(next);
    sections = usageSections(details);
    at = Date.now();
    draw();
  };

  const openCredits = () => {
    void invoke("open_url", { url: CREDITS_PAGE }).catch((e: unknown) => console.warn("opening OpenRouter credits:", e));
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

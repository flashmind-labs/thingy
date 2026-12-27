import { createElement } from "react";
import { placeWindowParts } from "./window-root.ts";
import { windowHost } from "./window-shell.tsx";
import { CreditsView } from "./credits-view.tsx";
// The pill left of the bell: OpenRouter credits, ElevenLabs character quota,
// and connected ChatGPT plan details, matching Beep's top-bar usage widget.
import { invoke, listen } from "../ui/tauri.ts";
import { ambient } from "../ui/active.ts";
import { pushLayer } from "../ui/escape.ts";
import { MOBILE } from "../ui/platform.ts";
import { pane } from "../bar/pane.ts";
import { AFTER_TURN_MS, EMPTY_PILL, REFRESH_MS, usagePillState, usageSections, type Credits, type UsageDetails, type UsagePillState, type UsageSection } from "./credits-state.ts";

/// Whether the header has room for the pill: on a phone, an open chat's title takes it.
function hasRoom(): boolean {
  const now = pane.current();
  return !MOBILE || now.view !== "chat" || now.session === null;
}

/// Draws the header's usage pill and keeps it current.
export function mountCredits() {
  let state: UsagePillState = EMPTY_PILL;
  let at = 0;
  let open = false;
  /// What the account and the open chat spent; empty from an old server.
  let sections: UsageSection[] = [];
  /// Counts reads, so one that comes back after a later one is dropped.
  let reads = 0;
  let leave: (() => void) | null = null;

  const draw = () => {
    const visible = state.visible && hasRoom();
    if (!visible) open = false;
    if (open && !leave) leave = pushLayer(() => toggle(false));
    if (!open && leave) { leave(); leave = null; }
    placeWindowParts({ credits: visible ? createElement(CreditsView, { state, open, at, sections, toggle: () => toggle(!open), openUrl }) : null });
  };

  const load = async () => {
    const read = ++reads;
    const now = pane.current();
    const session = now.view === "chat" ? now.session : null;
    const [next, details] = await Promise.all([
      invoke<Credits | null>("credits").catch((e: unknown) => { console.warn("reading credits:", e); return null; }),
      invoke<UsageDetails | null>("usage_details", { session }).catch((e: unknown) => { console.warn("reading usage:", e); return null; }),
    ]);

    if (read !== reads) return;
    state = usagePillState(next);
    sections = usageSections(details);
    at = Date.now();
    draw();
  };

  const openUrl = (url: string) => {
    void invoke("open_url", { url }).catch((e: unknown) => console.warn("opening url:", e));
  };

  const toggle = (to: boolean) => {
    open = to;
    draw();
    if (open) void load();
  };

  document.addEventListener("click", e => { if (open && !e.composedPath().includes(windowHost("credits"))) toggle(false); });
  window.addEventListener("thingy:credits-refresh", () => void load());
  if (MOBILE) pane.onChange(draw);
  // A finished turn changes its chat; the pill follows a few seconds later.
  const afterTurn = ambient(load, AFTER_TURN_MS);
  listen("sessions-changed", () => afterTurn());
  for (const name of ["link-state", "reconnected"]) listen(name, () => void load());
  setInterval(() => afterTurn(), REFRESH_MS);
  void load();
}

// Opens an email a card names: in the window's side panel, else in the reader
// over the chat. Focus goes back to the card's row when it closes.
import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { bar } from "../bar/core.ts";
import { openPanel } from "./panel.ts";
import { Reader } from "./reader-view.tsx";
import type { EmailRef } from "./reader-state.ts";

const overlays = createDocumentScope<"reader">();
let focusBack: HTMLElement | null = null;
let shown: string | null = null;

/// Shows `email` in the side panel, or over `host` where there is none, titled `title` until it is read. Opening the
/// email already shown, as the second click of a double click does, keeps it.
export function openReader(email: EmailRef, title: string, host: HTMLElement = bar) {
  if (host === bar && openPanel({ kind: "email", email, title })) return;
  const identity = `${email.app}:${email.id}:${email.account ?? ""}`;
  if (identity === shown && host.querySelector(".dreader")) return;
  shown = identity;
  const active = document.activeElement;
  focusBack = active instanceof HTMLElement && active !== document.body ? active : null;
  overlays.set([{ slot: "reader", host, identity, content: createElement(Reader, { email, title, onClose: closeReader }) }]);
}

export function closeReader() {
  overlays.remove(["reader"]);
  shown = null;
  if (focusBack?.isConnected) focusBack.focus();
  focusBack = null;
}

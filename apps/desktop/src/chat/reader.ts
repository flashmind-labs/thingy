// Opens an email an approval card names in the reader, over the chat, and
// gives focus back to the card's row when it closes.
import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { bar } from "../bar/core.ts";
import { Reader } from "./reader-view.tsx";
import type { EmailRef } from "./reader-state.ts";

const overlays = createDocumentScope<"reader">();
let focusBack: HTMLElement | null = null;
let shown: string | null = null;

/// Shows `email` over `host`, titled `title` until it is read. Opening the
/// email already shown, as the second click of a double click does, keeps it.
export function openReader(email: EmailRef, title: string, host: HTMLElement = bar) {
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

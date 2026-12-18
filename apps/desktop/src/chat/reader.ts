// Opens an email an approval card names in the reader, over the chat, and
// gives focus back to the card's row when it closes.
import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { bar } from "../bar/core.ts";
import { Reader } from "./reader-view.tsx";
import type { EmailRef } from "./reader-state.ts";

const overlays = createDocumentScope<"reader">();
let focusBack: HTMLElement | null = null;

/// Shows `email` over `host`, titled `title` until it is read.
export function openReader(email: EmailRef, title: string, host: HTMLElement = bar) {
  const active = document.activeElement;
  focusBack = active instanceof HTMLElement && active !== document.body ? active : null;
  overlays.set([{ slot: "reader", host, identity: `${email.app}:${email.id}`, content: createElement(Reader, { email, title, onClose: closeReader }) }]);
}

export function closeReader() {
  overlays.remove(["reader"]);
  if (focusBack?.isConnected) focusBack.focus();
  focusBack = null;
}

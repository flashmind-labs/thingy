// The connect screen over the window: opened on first run, by Settings' Change and by a
// `thingy://assistant` link that failed. connect-view.tsx draws it.
import { createElement } from "react";
import { createStore, useStore } from "zustand";
import { createDocumentView } from "../ui/document-root.tsx";
import { useLayer } from "../ui/parts.ts";
import { invoke } from "../ui/tauri.ts";
import { ConnectView } from "./connect-view.tsx";
import { readAssistant, type Assistant } from "./connect-state.ts";

interface ConnectScreen {
  shown: boolean;
  assistant: Assistant | null;
  linkError: string;
}

const screen = createStore<ConnectScreen>(() => ({ shown: false, assistant: null, linkError: "" }));
let whenConnected: () => void = () => {};
let host: HTMLElement | null = null;

/// Draws the screen once; it shows only while `shown`.
function mount() {
  if (host) return;
  host = document.createElement("div");
  document.body.append(host);
  createDocumentView(host).render(createElement(Screen));
  // While it shows, keys stay in it: nothing reaches the window behind.
  window.addEventListener("keydown", e => {
    if (!screen.getState().shown) return;
    if (e.key === "Escape" && canGoBack()) { e.preventDefault(); closeConnect(); }
    if (!(e.target instanceof Node && host?.contains(e.target)) || e.metaKey || e.ctrlKey) e.stopImmediatePropagation();
  }, true);
}

/// There is something to go back to once the app has an address.
const canGoBack = () => screen.getState().assistant?.address != null;

function Screen() {
  const { shown, assistant, linkError } = useStore(screen);
  useLayer(shown && assistant?.address != null, closeConnect);
  if (!shown) return null;
  return createElement(ConnectView, {
    linkError,
    back: assistant?.address != null ? closeConnect : null,
    connected: () => { closeConnect(); whenConnected(); },
  });
}

/// Tells the window when the screen connected the app.
export function onConnected(connected: () => void) {
  whenConnected = connected;
}

/// Shows the connect screen, with why a link failed when one did.
export function openConnect(linkError = "") {
  mount();
  screen.setState({ shown: true, linkError });
  invoke("assistant").then(value => screen.setState({ assistant: readAssistant(value) }), e => console.warn(e));
}

export function closeConnect() {
  screen.setState({ shown: false, linkError: "" });
}

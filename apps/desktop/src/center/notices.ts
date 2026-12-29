import { createElement } from "react";
import { placeWindowParts } from "./window-root.ts";
import { windowHost } from "./window-shell.tsx";
import { NoticesView } from "./notices-view.tsx";
// The bell at the right end of the window's header and the notifications pane
// it opens: what the assistant told the user on its own (a mail digest, an
// arrival, a review request). Alerts are notifications, not chats, until the
// user replies in one.
import { pane } from "../bar/pane.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { commandKey, WINDOWS } from "../ui/platform.ts";
import { type Completion, type WaitingPrompt, completed, waiting, resolved, alertIds, type Alerts, type Item, find, markRead, rows, unreadIds, without } from "./notices-state.ts";
import { onShownChange, paneShown } from "../ui/active.ts";
import { chatList, paneOn } from "./sidebar.ts";
import { go } from "./views.ts";
import { openIncomingShare } from "../share/incoming-view.tsx";
import { shares } from "../share/shares.ts";
import { pushLayer } from "../ui/escape.ts";

/// Opens the pane, on alert `session` when one is named. Set by `mountNotices`.
let show: (session: string | null) => void = () => {};

/// A notification's click: the pane with that alert opened.
export function showNotices(session: string | null) {
  show(session);
}

/// Draws the header's bell and keeps it current.
export function mountNotices() {
  const host = windowHost("bell");
  let items: Item[] = [];
  let open = false;
  let opened: string | null = null;
  let returnFocus: HTMLElement | null = null;
  /// An alert a click asked for before the list had come.
  let wanted: string | null = null;
  /// Its Escape layer while open: back to the list first, then closed.
  let leave: (() => void) | null = null;

  const setAlerts = (next: Alerts) => {
    const list = rows(next, items);
    // An opened alert that did not change keeps its view, and the reply typed in it.
    const same = open && opened && JSON.stringify(find(items, opened)) === JSON.stringify(find(list, opened));
    items = list;
    if (same) return draw();
    if (wanted && find(items, wanted)?.kind === "alert") opened = wanted;
    wanted = null;
    // An opened alert that is gone, dismissed or a chat now, shows the list.
    if (opened && !find(items, opened)) opened = null;
    if (opened) read([opened]);
    draw();
  };

  const focusList = (id?: string | null) => {
    const list = [...host.querySelectorAll<HTMLElement>(".nt-row")];
    (list.find(r => r.dataset.id === id) ?? list[0] ?? host.querySelector<HTMLElement>(".nt-pop"))?.focus();
  };

  const backToList = () => {
    const id = opened;
    opened = null;
    draw();
    focusList(id);
  };

  const toggle = (to: boolean, keyboard = false) => {
    if (to && !open) returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    open = to;
    if (!to) opened = null;
    draw();
    // Opening the pane reads what it shows.
    if (to) read(unreadIds(items));

    if (keyboard) {
      if (to) focusList();
      else (returnFocus?.isConnected ? returnFocus : host.querySelector<HTMLElement>(".nt-bell"))?.focus();
    }
  };

  const draw = () => {
    if (open && !leave) leave = pushLayer(() => { if (opened) backToList(); else toggle(false, true); });
    if (!open && leave) { leave(); leave = null; }
    const active = document.activeElement;
    const inPop = active instanceof HTMLElement && host.contains(active) && !!active.closest(".nt-pop");
    const focused = inPop ? active.closest<HTMLElement>(".nt-row") : null;
    const index = focused ? [...host.querySelectorAll(".nt-row")].indexOf(focused) : -1;
    const action = focused ? [...focused.querySelectorAll("button")].indexOf(active as HTMLButtonElement) : -1;
    const shown = opened ? find(items, opened) : null, { requests, incoming } = shares.getState();
    placeWindowParts({ notices: createElement(NoticesView, { items, open, shown, requests, incoming, openShare: id => { toggle(false); openIncomingShare(id); }, toggle: () => toggle(!open), back: backToList, dismiss, openItem, reply }) });

    if (focused && !focused.isConnected && open) {
      const list = [...host.querySelectorAll<HTMLElement>(".nt-row")];
      const row = list.find(r => r.dataset.id === focused.dataset.id) ?? list[Math.min(index, list.length - 1)];
      const control = row?.querySelectorAll("button")[action];
      (control && !control.disabled ? control : row ?? host.querySelector<HTMLElement>(".nt-pop button") ?? host.querySelector<HTMLElement>(".nt-pop"))?.focus();
    } else if (inPop && open && !shown && active === host.querySelector(".nt-pop")) {
      focusList();
    }
  };

  /// Marks `list` read, here and on the server.
  const read = (list: string[]) => {
    const fresh = list.filter(id => find(items, id)?.read === false);
    if (!fresh.length) return;
    items = markRead(items, fresh);
    draw();
    const ids = alertIds(items, fresh);
    if (ids.length) invoke("alerts_read", { ids }).catch(e => console.warn("reading alerts:", e));
  };

  const dismiss = (list: string[]) => {
    if (!list.length) return;
    const ids = alertIds(items, list);
    items = without(items, list);
    if (opened && list.includes(opened)) opened = null;
    draw();
    if (ids.length) invoke("alerts_dismiss", { ids }).catch(e => {
      console.warn("dismissing alerts:", e);
      void loadAlerts();
    });
  };

  /// A row's click: the alert opens in the pane, a chat opens directly.
  const openItem = (i: Item) => {
    read([i.id]);
    if (i.kind !== "alert") {
      toggle(false);
      go({ chat: { session: i.id } });
      return;
    }

    opened = i.id;
    draw();
  };

  /// A reply turns the alert into a chat: it leaves the pane and the chat opens with the reply sent.
  const reply = (i: Item, text: string) => {
    const message = text.trim();
    if (!message) return;
    items = without(items, [i.id]);
    toggle(false);
    go({ chat: { session: i.id } });
    pane.ask(i.id, message).catch(e => console.warn("replying to an alert:", e));
  };

  show = session => {
    const already = open;
    open = true;
    opened = session && find(items, session)?.kind === "alert" ? session : null;
    wanted = opened ? null : session;
    draw();
    if (opened) read([opened]);
    else if (!already) read(unreadIds(items));
  };

  const loadAlerts = async () => {
    try {
      setAlerts(await invoke<Alerts>("alerts_list"));
    } catch (e) {
      console.warn("reading alerts:", e);
    }
  };

  document.addEventListener("click", e => { if (open && !e.composedPath().includes(host)) toggle(false); });
  document.addEventListener("keydown", e => {
    if (!e.defaultPrevented && commandKey(e) && !(WINDOWS ? e.metaKey : e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "b" &&
        !(e.target instanceof Element && e.target.closest("[contenteditable]:not([contenteditable=false])"))) {
      e.preventDefault();
      toggle(!open, true);
    }
  });
  const foregroundChat = () => {
    const current = paneOn();
    return current.view === "chat" && paneShown() && document.hasFocus() ? current.session : null;
  };

  const clearVisibleChat = () => {
    const session = foregroundChat();
    const item = session ? find(items, session) : null;
    if (session && item && item.kind !== "alert") dismiss([session]);
  };

  const clearWaiting = (id: string) => {
    const next = resolved(items, id);
    if (next === items) return;
    items = next;
    draw();
  };

  pane.onChange(clearVisibleChat);
  onShownChange(clearVisibleChat, true);
  window.addEventListener("focus", clearVisibleChat);

  listen<Completion>("chat-completed", e => {
    const next = completed(items, e.payload, foregroundChat());
    if (next === items) return;
    items = next;
    draw();
  });
  listen<WaitingPrompt>("chat-waiting", e => {
    const title = chatList.find(c => c.id === e.payload.id)?.title || e.payload.title || "Chat";
    const next = waiting(items, { ...e.payload, title }, foregroundChat());
    if (next === items) return;
    items = next;
    draw();
  });
  listen<{ id: string }>("chat-waiting-cleared", e => clearWaiting(e.payload.id));
  listen<{ session: string }>("approval-answered", e => clearWaiting(e.payload.session));
  listen<{ session_id: string }>("work-resolved", e => clearWaiting(e.payload.session_id));
  listen<boolean>("signed-out", e => {
    if (e.payload) {
      items = [];
      toggle(false);
    }
  });
  shares.subscribe(draw);
  listen<Alerts>("alerts", e => setAlerts(e.payload));
  for (const name of ["link-state", "reconnected"]) listen(name, () => void loadAlerts());
  draw();
  void loadAlerts();
}

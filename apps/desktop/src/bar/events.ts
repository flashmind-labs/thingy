import { turnState } from "../chat/turn-state.ts";
import { loadRunning } from "../lists/routines.ts";
import "./keys.ts";

import { approvalNotice, answeredTurns } from "../chat/approval-cards.ts";
import { renderChat } from "../chat/chat.ts";
import { watchRun } from "../chat/runs.ts";
import { loadChats, markSeen } from "../chat/chats.ts";
import { copy } from "../ui/parts.ts";
import { bar, here, live, type LinkState, PANE, S } from "./core.ts";
import { learnedHotkey, refreshHints } from "./hints.ts";
import { refreshSession } from "../chat/history.ts";
import { drawLink, renderRevoked } from "./link.ts";
import { openImageStudio } from "../chat/image-edits-state.ts";
import { openViewer } from "../chat/media.ts";
import { closePanel, panelKind } from "../chat/panel.ts";
import { forgetHeight } from "./size.ts";
import { show } from "./views.ts";
import { copyCode } from "../chat/turnrows.ts";
import { COPY_ICON, ICON } from "../ui/icons.tsx";
import { loadHeldPicture } from "../share/other-text.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { ambient, paneShown } from "../ui/active.ts";

/// A button that says what it did for a moment, then goes back.
interface UndoButton extends HTMLElement {
  undo?: ReturnType<typeof setTimeout>;
}

// Only the Option double tap shows the bar without naming a view.
if (!PANE) listen<string | null>("bar-shown", e => { forgetHeight(); if (e.payload == null) learnedHotkey(); show(e.payload); });
listen<boolean>("signed-out", e => { S.signedOut = e.payload; });
// Show the assistant on screen changed, here or in Settings.
listen<boolean>("avatar-shown", e => { S.avatar = e.payload === true; refreshHints(); });
listen<LinkState>("link-state", async e => {
  S.link = e.payload;
  // Signed out while the bar shows the assistant: it opens on signing in instead.
  if (S.signedOut && S.view !== "settings" && S.view !== "link") return void show(null);

  if (S.view === "link" && S.link === "linked") {
    clearInterval(S.timer);
    drawLink("linked");
    setTimeout(renderChat, 1800);
  } else if (S.link === "revoked") {
    renderRevoked();
  }
});
// Outside the list, a reload only refreshes the cache it opens with.
export const listIdle = () => S.view !== "chats" || (!S.chats.query && S.chats.mode === "list");
// While the bar is hidden a change only marks these; each runs once when it shows.
const reloadChats = ambient(() => { if (listIdle()) loadChats(""); }, 0, paneShown);
/// Redraws chat `id` when it is the one on screen, or once its run ends.
function refreshShown(id: string | null) {
  if (S.view !== "chat" || !id || id !== S.session) return;
  const current = here();
  if (current?.run) current.refreshAfter = true;
  else refreshSession(id).then(() => watchRun(id));
}

// A reply that came while the window was away is read on coming back to it.
window.addEventListener("focus", () => { markSeen(S.cache); reloadChats(); });

listen<string | null>("sessions-changed", e => {
  refreshShown(e.payload);
  reloadChats();
  // A run started or ended: Routines offers Run now accordingly.
  if (S.view === "routines") void loadRunning();
});
// Tool labels and arguments that arrived after the chat was drawn.
listen<string>("chat-details", e => refreshShown(e.payload));

/// Shows `done` in button `b` for a moment, then `back` again.
function flash(b: UndoButton, done: string, back: string) {
  b.innerHTML = done;
  clearTimeout(b.undo);
  b.undo = setTimeout(() => { b.innerHTML = back; }, 1200);
}

// Links in replies open in the browser. A product card's corner button
// copies its link instead.
bar.addEventListener("click", e => {
  const t = e.target as HTMLElement;
  // The sanitized markup of replies and cards brings its own copy buttons: a
  // product card's copies its link, a code block's or a quote's its text.
  const link = t.closest<UndoButton>(".dprod-copy[data-copy]");

  if (link) {
    e.preventDefault();
    copy(link.dataset.copy ?? "");
    return flash(link, ICON.check, COPY_ICON);
  }

  if (loadHeldPicture(t)) return e.preventDefault();

  const code = t.closest<HTMLElement>(".dcoderen.agent [data-copy]");
  if (code) return copyCode(code);

  const img = t.closest<HTMLImageElement>(".dcoderen.agent img");

  if (img && !img.closest("a, .dprods, .drecs, .oui-block")) {
    const pic = { url: img.currentSrc || img.src, caption: img.alt };
    if (img.referrerPolicy !== "no-referrer" && !img.closest(".turn.copied") && openImageStudio({ pictures: [pic], at: 0, chatSession: S.session })) {
      if (panelKind.getState().kind === "pictures") closePanel();
      return;
    }
    return openViewer([pic], 0);
  }

  const a = t.closest<HTMLAnchorElement>("a[href]");
  if (!a) return;
  e.preventDefault();

  invoke("open_url", { url: a.href }).catch(() => {});
});

// Product pictures show over their placeholder once loaded; a broken one
// leaves the placeholder. The product cards React draws handle their own.
const isProductPic = (t: EventTarget | null): t is Element => t instanceof Element && t.matches(".dprod-img img, .drec img") && !t.closest(".files > .dprods");
bar.addEventListener("load", e => { if (isProductPic(e.target)) e.target.classList.add("on"); }, true);
bar.addEventListener("error", e => { if (isProductPic(e.target)) e.target.remove(); }, true);

// An approval answered in another webview: its card here goes and the chat
// follows the run the answer resumed. The bar has usually settled it already
// from live mode's "answered" event, which comes first.
listen<{ session: string; query_id: string } | null>("approval-answered", e => {
  const { session, query_id } = e.payload ?? {};
  if (query_id) answeredTurns.mark(query_id, session ?? null);
  const en = live.get(session!), pending = en?.approval;
  if (!en || !pending || pending.queryId !== query_id) return;
  en.approval = null;
  approvalNotice(pending.turn, pending.queryId, "Answered");
  turnState(pending.turn).done = false;
  if (!en.run) live.delete(session!);
  if (session !== S.session || S.view !== "chat") return;
  refreshHints();
  refreshSession(session).then(() => watchRun(session));
});

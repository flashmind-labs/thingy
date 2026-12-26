// Touch swipe gestures on mobile: swipe right to open the sidebar drawer,
// swipe left to close the drawer or start a new chat, with live finger tracking.
import { MOBILE } from "../ui/platform.ts";
import { layerOpen } from "../ui/escape.ts";
import { settingsIsOpen } from "../settings/sheet.ts";
import { S } from "../bar/core.ts";
import { closeDrawer, isDrawerOpen, openDrawer } from "./window-shell.tsx";
import { goHome } from "./views.ts";

const IGNORE_SELECTOR =
  "input,textarea,select,pre,code,table,.katex,a,.dmodel-pick,.nt-pop,.cc-set,.cc-pal";

let initialized = false;

export function initMobileSwipe() {
  if (!MOBILE || initialized || typeof document === "undefined") return;
  initialized = true;

  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  let drag: {
    x: number;
    y: number;
    distance: number;
    action: "pending" | "open" | "close" | "new" | "back";
    pane: HTMLElement | null;
    side: HTMLElement | null;
    scrim: HTMLElement | null;
  } | null = null;

  function atHome(): boolean {
    return S.link !== "linked" || (S.view === "chat" && S.session === null);
  }

  function canSwipeNew(): boolean {
    if (S.link !== "linked") return false;
    // Already on an empty new chat: nothing to swipe away.
    if (S.view === "chat" && S.session === null) return false;
    return true;
  }

  function clearDragStyles(d: NonNullable<typeof drag>) {
    d.pane?.classList.remove("swiping");
    d.pane?.style.removeProperty("--swipe");
    d.side?.classList.remove("dragging");
    d.side?.style.removeProperty("--slide");
    d.scrim?.classList.remove("dragging");
    d.scrim?.style.removeProperty("--slide");
  }

  function cancel() {
    if (!drag) return;
    clearDragStyles(drag);
    drag = null;
  }

  function start(event: TouchEvent) {
    if (drag) {
      cancel();
      return;
    }
    if (layerOpen() || settingsIsOpen()) return;
    const touch = event.touches[0];
    const target = event.target;
    if (
      !touch ||
      event.touches.length !== 1 ||
      !(target instanceof Element) ||
      target.closest(IGNORE_SELECTOR)
    ) {
      return;
    }
    const visible = isDrawerOpen();
    const inMain = !!target.closest(".cc-main");
    if (!visible && !inMain) return;
    // Leave Android's system back-gesture edge zones alone when the drawer is closed.
    if (!visible && (touch.clientX < 28 || touch.clientX > window.innerWidth - 28)) {
      return;
    }
    // Only enable drawer swipe when the viewport is in narrow drawer mode.
    const narrow = window.matchMedia("(max-width: 720px), (hover: none) and (pointer: coarse)").matches;
    if (!narrow) return;

    drag = {
      x: touch.clientX,
      y: touch.clientY,
      distance: 0,
      action: "pending",
      pane: document.getElementById("pane-box"),
      side: document.getElementById("side"),
      scrim: document.querySelector<HTMLElement>(".cc-drawer-scrim"),
    };
  }

  function move(event: TouchEvent) {
    const touch = event.touches[0];
    if (!drag || !touch) return;
    const dx = touch.clientX - drag.x;
    const visible = isDrawerOpen();

    if (drag.action === "pending") {
      const dy = Math.abs(touch.clientY - drag.y);
      if (Math.max(dy, Math.abs(dx)) < 10) return;
      if (Math.abs(dx) < dy * 1.6 || window.getSelection()?.isCollapsed === false) {
        drag = null;
        return;
      }
      if (visible && dx < 0) {
        drag.action = "close";
      } else if (!visible && dx > 0 && atHome() && drag.side) {
        drag.action = "open";
      } else if (!visible && dx > 0 && !atHome()) {
        drag.action = "back";
      } else if (!visible && dx < 0 && canSwipeNew()) {
        drag.action = "new";
      } else {
        drag = null;
        return;
      }

      if (drag.action === "new" || drag.action === "back") {
        drag.pane?.classList.add("swiping");
      } else {
        drag.side?.classList.add("dragging");
        drag.scrim?.classList.add("dragging");
      }
    }

    drag.distance = Math.max(0, drag.action === "open" || drag.action === "back" ? dx : -dx);
    if (reduced.matches) return;

    if (drag.action === "new") {
      drag.pane?.style.setProperty("--swipe", `${-Math.min(96, drag.distance * 0.46)}px`);
    } else if (drag.action === "back") {
      drag.pane?.style.setProperty("--swipe", `${Math.min(96, drag.distance * 0.46)}px`);
    } else if (drag.side) {
      const width = drag.side.offsetWidth || 300;
      const fraction = Math.min(1, drag.distance / width);
      const slide = String(visible ? 1 - fraction : fraction);
      drag.side.style.setProperty("--slide", slide);
      drag.scrim?.style.setProperty("--slide", slide);
    }
  }

  function finish(event: TouchEvent) {
    if (!drag) return;
    const current = drag;
    drag = null;
    const visible = isDrawerOpen();
    const commit =
      event.type === "touchend" &&
      current.distance >= Math.min(88, window.innerWidth * 0.22);

    clearDragStyles(current);

    if (current.action === "new" || current.action === "back") {
      if (commit) goHome();
    } else if (current.action === "open" && commit && !visible) {
      openDrawer();
    } else if (current.action === "close" && commit && visible) {
      closeDrawer();
    }
  }

  document.addEventListener("touchstart", start, { passive: true });
  document.addEventListener("touchmove", move, { passive: true });
  document.addEventListener("touchend", finish);
  document.addEventListener("touchcancel", finish);
}

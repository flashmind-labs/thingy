// Right-click menus in the window, and the sheet that asks before a step
// that cannot be undone, such as removing a machine.
import { focusBack, openSheet } from "./parts.ts";
import { createElement } from "react";
import { flushSync } from "react-dom";
import { createDocumentScope } from "./document-root.tsx";
import { ConfirmView, MenuBox, RenameView, type MenuPlace } from "./menu-views.tsx";

/// A line that does something; `warn` reads it in red.
export interface MenuItem {
  label: string;
  warn?: boolean;
  disabled?: boolean;
  on: () => void;
}

let open: { close: () => void; by: HTMLElement | null } | null = null;

/// Opens a menu titled `title` where `e` was clicked, in place of the system's.
export function openMenu(e: MouseEvent, title: string, items: readonly MenuItem[]) {
  e.preventDefault();
  e.stopPropagation();
  showMenu({ x: e.clientX, y: e.clientY }, title, items);
}

/// Opens a menu above the button `by`, or closes the one it opened.
export function openMenuBy(by: HTMLElement, title: string, items: readonly MenuItem[]) {
  if (open?.by === by) return closeMenu();
  showMenu(by, title, items);
}

function showMenu(at: MenuPlace, title: string, items: readonly MenuItem[]) {
  closeMenu();
  const back = document.activeElement;
  const owner = createDocumentScope<"menu">();
  let MenuView: typeof import("./context-menu-view.tsx").ContextMenu | null = null;
  const mine = { by: at instanceof HTMLElement ? at : null, close: () => { owner.dispose(); if (open === mine) open = null; } };
  const choose = (index: number) => {
    mine.close();
    items[index].on();
  };
  const escape = () => { mine.close(); focusBack(back); };
  const draw = () => {
    const View = MenuView;
    owner.set([{ slot: "menu", host: document.body, content: createElement(MenuBox, { at, close: mine.close, escape }, View ? createElement(View, { title, items, choose }) : null) }]);
  };

  draw();
  open = mine;
  void import("./context-menu-view.tsx").then(({ ContextMenu }) => {
    if (open !== mine) return;
    MenuView = ContextMenu;
    draw();
  });
}

export function closeMenu() {
  open?.close();
}

/// What the confirm sheet says and does.
export interface ConfirmOptions {
  title: string;
  /// What happens.
  text: string;
  /// The button that does it, such as "Remove".
  action: string;
  /// Does it; a failure shows in the sheet, which stays open to try again.
  run: () => Promise<unknown>;
}

/// Asks before `options.run`: Esc or Cancel closes the sheet, the action
/// button runs it and closes the sheet once it worked.
export function confirmSheet(options: ConfirmOptions) {
  closeMenu();
  let busy = false;
  const { close: shut, render } = openSheet(options.title, "am-sheet", {
    canClose: () => !busy,
    onKey: event => {
      if (event.key === "Escape") { event.preventDefault(); close(); }
      event.stopImmediatePropagation();
      return true;
    },
  });
  const close = () => { if (!busy) shut(); };
  flushSync(() => render(createElement(ConfirmView, { options, close, pending: value => { busy = value; } })));
}

export interface RenameOptions { title: string; value: string; run(text: string): Promise<unknown> }

/// Saves a renamed value while keeping the draft available after a failure.
export function renameSheet(options: RenameOptions) {
  closeMenu();
  let busy = false;
  const { close: shut, render } = openSheet(options.title, "am-sheet", { canClose: () => !busy });
  const close = () => { if (!busy) shut(); };
  flushSync(() => render(createElement(RenameView, { options, close, pending: value => { busy = value; } })));
}

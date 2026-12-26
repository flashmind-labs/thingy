import { createHistory, createRootRoute, createRoute, createRouter, type HistoryLocation } from "@tanstack/react-router";
import type { Location } from "./state.ts";

declare module "@tanstack/history" {
  interface HistoryState { page?: Location | null }
}

const MAX_PAGES = 100;
const PANE = "/pane";
const root = createRootRoute();
const routeTree = root.addChildren([
  createRoute({ getParentRoute: () => root, path: "/" }),
  createRoute({ getParentRoute: () => root, path: PANE }),
]);

type ParsedHistoryState = HistoryLocation["state"];
interface Entry { path: string; state: ParsedHistoryState }

/// Router history owns navigation state; typed state keeps the pane's targets private.
export class WindowHistory {
  private entries: Entry[] = [{ path: "/", state: { __TSR_index: 0, page: null } }];
  private index = 0;
  private listeners = new Set<() => void>();
  private notify() { for (const cb of this.listeners) cb(); }
  subscribe(cb: () => void): () => void {
    this.listeners.add(cb);
    return () => { this.listeners.delete(cb); };
  }
  readonly history = createHistory({
    getLocation: () => { const entry = this.entries[this.index]; return { href: entry.path, pathname: entry.path, search: "", hash: "", state: entry.state }; },
    getLength: () => this.entries.length,
    pushState: (path, state: ParsedHistoryState) => {
      this.entries.splice(this.index + 1, this.entries.length, { path, state });
      this.index++;
      if (this.entries.length > MAX_PAGES + 1) { this.entries.shift(); this.index--; this.entries.forEach((entry, index) => { entry.state.__TSR_index = index; }); }
    },
    replaceState: (path, state: ParsedHistoryState) => { this.entries[this.index] = { path, state }; },
    go: delta => { this.index = Math.max(0, Math.min(this.entries.length - 1, this.index + delta)); },
    back: () => { this.index = Math.max(0, this.index - 1); },
    forward: () => { this.index = Math.min(this.entries.length - 1, this.index + 1); },
    createHref: path => path,
  });
  // The pane owns its scroll position; the router must not reset it.
  readonly router = createRouter({ routeTree, history: this.history, scrollRestoration: () => false });

  start(page: Location) { this.history.replace(PANE, { page }); this.notify(); }
  visit(page: Location, next: Location) {
    if (JSON.stringify(page) === JSON.stringify(next)) return;
    this.history.push(PANE, { page: next });
    this.notify();
  }
  back() { return this.step(false); }
  forward() { return this.step(true); }
  canGoBack(): boolean { return this.index > 0; }
  private step(forward: boolean): Location | null {
    if (forward ? this.index >= this.entries.length - 1 : this.index <= 0) return null;
    if (forward) this.history.forward(); else this.history.back();
    this.notify();
    return this.history.location.state.page ?? null;
  }
}

export const windowHistory = new WindowHistory();

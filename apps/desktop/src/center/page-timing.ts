import type { PaneTarget } from "../bar/pane.ts";
import type { View } from "../bar/core.ts";

/// A page's name for timings: never a chat's id.
export function pageName(target: PaneTarget | View): string {
  if (target === null) return "pane";
  if (typeof target === "string") return target;
  if ("dashboard" in target) return "dashboard";
  return "chat";
}

/// Times the first painted frame after the current page's mount finishes.
export class PageTiming {
  private visit = 0;
  private readonly record: (page: string, ms: number) => void;
  constructor(record: (page: string, ms: number) => void) { this.record = record; }

  start(page: string): (mountedPage?: string) => void {
    const at = performance.now(), visit = ++this.visit, visible = !document.hidden;
    return mountedPage => requestAnimationFrame(() => requestAnimationFrame(() => {
      if (visible && !document.hidden && visit === this.visit) this.record(mountedPage ?? page, performance.now() - at);
    }));
  }
}

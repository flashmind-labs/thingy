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
  private readonly now: () => number;
  private readonly frame: (callback: () => void) => void;
  private readonly visible: () => boolean;
  private readonly record: (page: string, ms: number) => void;
  constructor(
    now: () => number, frame: (callback: () => void) => void,
    visible: () => boolean, record: (page: string, ms: number) => void,
  ) { this.now = now; this.frame = frame; this.visible = visible; this.record = record; }

  start(page: string): (mountedPage?: string) => void {
    const at = this.now(), visit = ++this.visit, visible = this.visible();
    return mountedPage => this.frame(() => this.frame(() => {
      if (visible && this.visible() && visit === this.visit) this.record(mountedPage ?? page, this.now() - at);
    }));
  }
}

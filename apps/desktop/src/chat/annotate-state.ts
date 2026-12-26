// Region annotation state and formatting for the side panel's file and picture viewers.
import { columnName } from "./sheet-state.ts";
import type { FilePreview } from "./panel-state.ts";

export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

export type AnnotateSource =
  | { kind: "pdf"; name: string }
  | { kind: "sheet"; name: string }
  | { kind: "picture"; name: string }
  | { kind: "text"; name: string };

export type AnnotationLocation =
  | { kind: "pdf"; name: string; pages: number[] }
  | { kind: "sheet"; name: string; sheet: string; range: string | null }
  | { kind: "picture"; name: string }
  | { kind: "text"; name: string; excerpt: string };

export interface CapturedRegion {
  location: AnnotationLocation;
  picture: string | null;
}

/// Smallest drag, in pixels on each side, that counts as a region rather than a click.
export const MIN_REGION_PX = 12;

/// Longest text excerpt quoted from a text or Markdown file.
export const MAX_EXCERPT_CHARS = 1200;

/// Whether the panel's preview supports region annotation.
export function canAnnotate(preview: FilePreview): boolean {
  return preview === "pdf" || preview === "sheet" || preview === "markdown" || preview === "text";
}

/// Maps a file preview to its annotation source kind, or null when unsupported.
export function annotateSourceFor(preview: FilePreview, name: string): AnnotateSource | null {
  switch (preview) {
    case "pdf": return { kind: "pdf", name };
    case "sheet": return { kind: "sheet", name };
    case "markdown":
    case "text": return { kind: "text", name };
    case "page":
    case "model": return null;
  }
}

/// Normalizes a drag between `start` and `end`, clamped inside `bounds`.
export function normalizeRect(start: Point, end: Point, bounds: Rect): Rect {
  const clampX = (x: number) => Math.max(bounds.left, Math.min(bounds.left + bounds.width, x));
  const clampY = (y: number) => Math.max(bounds.top, Math.min(bounds.top + bounds.height, y));
  const x1 = clampX(start.x), x2 = clampX(end.x);
  const y1 = clampY(start.y), y2 = clampY(end.y);
  return {
    left: Math.min(x1, x2),
    top: Math.min(y1, y2),
    width: Math.abs(x2 - x1),
    height: Math.abs(y2 - y1),
  };
}

export function isSelectionLargeEnough(rect: Rect): boolean {
  return rect.width >= MIN_REGION_PX && rect.height >= MIN_REGION_PX;
}

/// The overlap of `a` and `b`, or null when they do not overlap.
export function intersectRect(a: Rect, b: Rect): Rect | null {
  const left = Math.max(a.left, b.left);
  const top = Math.max(a.top, b.top);
  const right = Math.min(a.left + a.width, b.left + b.width);
  const bottom = Math.min(a.top + a.height, b.top + b.height);
  if (right <= left || bottom <= top) return null;
  return { left, top, width: right - left, height: bottom - top };
}

/// Scales `width` x `height` down so neither side exceeds `maxSide`.
export function fitSize(width: number, height: number, maxSide: number): { width: number; height: number } {
  const safeW = Math.max(1, width);
  const safeH = Math.max(1, height);
  const scale = Math.min(1, maxSide / Math.max(safeW, safeH));
  return {
    width: Math.max(1, Math.round(safeW * scale)),
    height: Math.max(1, Math.round(safeH * scale)),
  };
}

/// Formats 1-based inclusive row/column bounds as an A1 range, e.g. `Sheet1!B2:D5`.
export function formatCellRange(sheet: string, minRow: number, maxRow: number, minCol: number, maxCol: number): string {
  const start = `${columnName(Math.max(0, minCol - 1))}${Math.max(1, minRow)}`;
  const end = `${columnName(Math.max(0, maxCol - 1))}${Math.max(1, maxRow)}`;
  const span = start === end ? start : `${start}:${end}`;
  return sheet ? `${sheet}!${span}` : span;
}

/// Short badge label for the comment popover and message header.
export function locationLabel(location: AnnotationLocation): string {
  switch (location.kind) {
    case "pdf": {
      if (location.pages.length === 0) return location.name;
      const first = location.pages[0], last = location.pages[location.pages.length - 1];
      const pages = first === last ? `Page ${first}` : `Pages ${first}-${last}`;
      return `${location.name} (${pages})`;
    }
    case "sheet": {
      if (location.range) return `${location.name} (${location.range})`;
      return location.sheet ? `${location.name} (${location.sheet})` : location.name;
    }
    case "picture":
    case "text":
      return location.name;
  }
}

/// Formats the annotation metadata, optional text excerpt, and user comment for chat.
export function formatAnnotationMessage(location: AnnotationLocation, comment: string): string {
  const header = `[${locationLabel(location)}]`;
  const trimmed = comment.trim();

  if (location.kind === "text") {
    const clean = location.excerpt.trim();
    const clipped = clean.length > MAX_EXCERPT_CHARS ? `${clean.slice(0, MAX_EXCERPT_CHARS)}...` : clean;
    const quoted = clipped
      ? clipped.split("\n").map(line => `> ${line}`).join("\n")
      : "";
    return [header, quoted, trimmed].filter(Boolean).join("\n\n");
  }

  return trimmed ? `${header}\n${trimmed}` : header;
}

/// Places a comment popover below `selection` (or above if it would overflow), clamped in `bounds`.
export function popoverPosition(
  selection: Rect,
  bounds: Rect,
  popover: { width: number; height: number },
  gap = 8,
): Point {
  const maxLeft = Math.max(bounds.left + gap, bounds.left + bounds.width - popover.width - gap);
  const left = Math.max(bounds.left + gap, Math.min(maxLeft, selection.left));

  const below = selection.top + selection.height + gap;
  const above = selection.top - popover.height - gap;
  const maxTop = Math.max(bounds.top + gap, bounds.top + bounds.height - popover.height - gap);

  let top = below;
  if (below + popover.height + gap > bounds.top + bounds.height) {
    top = above >= bounds.top + gap ? above : maxTop;
  }

  return { x: Math.round(left), y: Math.round(Math.max(bounds.top + gap, top)) };
}

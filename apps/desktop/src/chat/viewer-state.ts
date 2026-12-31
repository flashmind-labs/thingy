// The image viewer's zoom and pan.

/// How a picture shows: at `scale` of its own size, moved by `x`, `y`
/// from the top left of its box. `fit` keeps it fitted as the box resizes.
export interface ImageView {
  scale: number;
  x: number;
  y: number;
  fit: boolean;
}

export const ZOOM_MIN = 0.05;
export const ZOOM_MAX = 16;

/// `v` zoomed by `factor` about the point `px`, `py` of the box, so the
/// spot under the pointer stays there.
export function zoomAt(v: ImageView, factor: number, px: number, py: number): ImageView {
  const scale = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, v.scale * factor));
  const k = scale / v.scale;
  return { scale, x: px - (px - v.x) * k, y: py - (py - v.y) * k, fit: false };
}

/// The fingers on a picture, by pointer id, at their last positions.
export type Touches = Map<number, { x: number; y: number }>;

/// A move of one of two fingers: how far they spread (`factor`) about their
/// midpoint and how far that midpoint moved. Null with fewer or more fingers.
export function pinchStep(touches: Touches, id: number, x: number, y: number) {
  const before = [...touches.values()];
  if (!touches.has(id)) return null;
  touches.set(id, { x, y });
  if (before.length !== 2) return null;

  const after = [...touches.values()];
  const gap = (p: { x: number; y: number }[]) => Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y);
  const mid = (p: { x: number; y: number }[]) => ({ x: (p[0].x + p[1].x) / 2, y: (p[0].y + p[1].y) / 2 });
  const from = mid(before), to = mid(after), start = gap(before);
  return { factor: start > 0 ? gap(after) / start : 1, x: to.x, y: to.y, dx: to.x - from.x, dy: to.y - from.y };
}

/// Resolution-independent zoom and center focus point `(focusU, focusV)` inside
/// a fitted `object-fit: contain` picture, so two side-by-side images stay locked
/// on the exact same relative spot and magnification.
export interface NormalizedImageFocus {
  readonly scale: number;
  readonly focusU: number;
  readonly focusV: number;
  readonly fit: boolean;
}

function containBox(
  boxWidth: number,
  boxHeight: number,
  naturalWidth: number,
  naturalHeight: number,
): { left: number; top: number; width: number; height: number } {
  if (boxWidth <= 0 || boxHeight <= 0 || naturalWidth <= 0 || naturalHeight <= 0) {
    return { left: 0, top: 0, width: Math.max(1, boxWidth), height: Math.max(1, boxHeight) };
  }
  const scale = Math.min(boxWidth / naturalWidth, boxHeight / naturalHeight);
  const width = naturalWidth * scale;
  const height = naturalHeight * scale;
  return {
    left: (boxWidth - width) / 2,
    top: (boxHeight - height) / 2,
    width: Math.max(1, width),
    height: Math.max(1, height),
  };
}

/// Reads the normalized `(focusU, focusV)` point of the picture currently shown
/// at the center of `(boxWidth, boxHeight)`.
export function focusOfView(
  view: ImageView,
  boxWidth: number,
  boxHeight: number,
  naturalWidth: number,
  naturalHeight: number,
): NormalizedImageFocus {
  if (view.fit || view.scale <= 1.005 || boxWidth <= 0 || boxHeight <= 0) {
    return { scale: 1, focusU: 0.5, focusV: 0.5, fit: true };
  }
  const fit = containBox(boxWidth, boxHeight, naturalWidth, naturalHeight);
  const unscaledCenterX = (boxWidth / 2 - view.x) / view.scale;
  const unscaledCenterY = (boxHeight / 2 - view.y) / view.scale;
  return {
    scale: view.scale,
    focusU: (unscaledCenterX - fit.left) / fit.width,
    focusV: (unscaledCenterY - fit.top) / fit.height,
    fit: false,
  };
}

/// Computes the `ImageView` that places `(focus.focusU, focus.focusV)` at the
/// center of `(boxWidth, boxHeight)` at `focus.scale`.
export function viewForFocus(
  focus: NormalizedImageFocus,
  boxWidth: number,
  boxHeight: number,
  naturalWidth: number,
  naturalHeight: number,
): ImageView {
  if (focus.fit || focus.scale <= 1.005 || boxWidth <= 0 || boxHeight <= 0) {
    return { scale: 1, x: 0, y: 0, fit: true };
  }
  const scale = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, focus.scale));
  const fit = containBox(boxWidth, boxHeight, naturalWidth, naturalHeight);
  return {
    scale,
    x: boxWidth / 2 - scale * (fit.left + focus.focusU * fit.width),
    y: boxHeight / 2 - scale * (fit.top + focus.focusV * fit.height),
    fit: false,
  };
}

// Freeform lasso polygon simplification, bounding-box clamping, canvas guide painting,
// and normalized 0..1000 polygon serialization for pixel-locked image edits.
import type { ColorRegion, CropBoxLimit, RegionColor } from "./image-edits-state.ts";

export type LassoPoint = readonly [u: number, v: number];

export interface EditPoint1000 {
  readonly x: number;
  readonly y: number;
}

export interface EditPolygon1000 {
  readonly points: readonly EditPoint1000[];
}

export interface UnitBounds {
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
}

export const MAX_LASSO_POINTS = 128;
export const MIN_LASSO_SPAN = 0.02;

function clamp01(value: number): number {
  return Math.max(0, Math.min(1, value));
}

function unionBounds(boxes: readonly UnitBounds[]): { minU: number; minV: number; maxU: number; maxV: number } | null {
  if (boxes.length === 0) return null;
  let minU = 1, minV = 1, maxU = 0, maxV = 0;
  for (const b of boxes) {
    if (b.left < minU) minU = b.left;
    if (b.top < minV) minV = b.top;
    if (b.left + b.width > maxU) maxU = b.left + b.width;
    if (b.top + b.height > maxV) maxV = b.top + b.height;
  }
  return { minU, minV, maxU, maxV };
}

export function isLassoRegion(
  region: { readonly points?: readonly (readonly [number, number])[] | null },
): region is { readonly points: readonly LassoPoint[] } {
  return Array.isArray(region.points) && region.points.length >= 3;
}

export function lassoBounds(points: readonly (readonly [number, number])[]): UnitBounds {
  if (points.length === 0) {
    return { left: 0, top: 0, width: 0, height: 0 };
  }
  let minU = 1, minV = 1, maxU = 0, maxV = 0;
  for (const pt of points) {
    const u = clamp01(pt[0]);
    const v = clamp01(pt[1]);
    if (u < minU) minU = u;
    if (v < minV) minV = v;
    if (u > maxU) maxU = u;
    if (v > maxV) maxV = v;
  }
  return {
    left: minU,
    top: minV,
    width: Math.max(0, maxU - minU),
    height: Math.max(0, maxV - minV),
  };
}

/// Clamps each newly drawn lasso vertex so the active loop (and its union with `otherBoxes`
/// in `Crop` mode) stays inside the selected model's maximum square crop tile.
export function clampLassoDrawPoint(
  existingPoints: readonly (readonly [number, number])[],
  next: readonly [number, number],
  limit: CropBoxLimit | null,
  otherBoxes: readonly UnitBounds[] = [],
): LassoPoint {
  const rawU = clamp01(next[0]);
  const rawV = clamp01(next[1]);
  if (!limit) return [rawU, rawV];

  let minAllowedU = 0;
  let maxAllowedU = 1;
  let minAllowedV = 0;
  let maxAllowedV = 1;

  if (existingPoints.length > 0) {
    const cur = lassoBounds(existingPoints);
    const curMaxU = cur.left + cur.width;
    const curMaxV = cur.top + cur.height;
    minAllowedU = Math.max(minAllowedU, curMaxU - limit.maxSpanU);
    maxAllowedU = Math.min(maxAllowedU, cur.left + limit.maxSpanU);
    minAllowedV = Math.max(minAllowedV, curMaxV - limit.maxSpanV);
    maxAllowedV = Math.min(maxAllowedV, cur.top + limit.maxSpanV);
  }

  const others = unionBounds(otherBoxes);
  if (others) {
    const uMin = Math.max(0, others.maxU - limit.maxSpanU);
    const uMax = Math.min(1, others.minU + limit.maxSpanU);
    if (uMin <= uMax && Math.max(minAllowedU, uMin) <= Math.min(maxAllowedU, uMax)) {
      minAllowedU = Math.max(minAllowedU, uMin);
      maxAllowedU = Math.min(maxAllowedU, uMax);
    }
    const vMin = Math.max(0, others.maxV - limit.maxSpanV);
    const vMax = Math.min(1, others.minV + limit.maxSpanV);
    if (vMin <= vMax && Math.max(minAllowedV, vMin) <= Math.min(maxAllowedV, vMax)) {
      minAllowedV = Math.max(minAllowedV, vMin);
      maxAllowedV = Math.min(maxAllowedV, vMax);
    }
  }

  return [
    clamp01(Math.max(minAllowedU, Math.min(maxAllowedU, rawU))),
    clamp01(Math.max(minAllowedV, Math.min(maxAllowedV, rawV))),
  ];
}

function perpDistSq(
  pt: LassoPoint,
  a: LassoPoint,
  b: LassoPoint,
): number {
  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const lenSq = dx * dx + dy * dy;
  if (lenSq <= 1e-12) {
    const px = pt[0] - a[0];
    const py = pt[1] - a[1];
    return px * px + py * py;
  }
  const t = Math.max(0, Math.min(1, ((pt[0] - a[0]) * dx + (pt[1] - a[1]) * dy) / lenSq));
  const cx = a[0] + t * dx;
  const cy = a[1] + t * dy;
  return (pt[0] - cx) * (pt[0] - cx) + (pt[1] - cy) * (pt[1] - cy);
}

function rdpOpenChain(points: readonly LassoPoint[], epsSq: number): LassoPoint[] {
  if (points.length <= 2) return [...points];
  const first = points[0];
  const last = points[points.length - 1];
  let maxDistSq = -1;
  let splitIdx = 0;

  for (let i = 1; i < points.length - 1; i++) {
    const dSq = perpDistSq(points[i], first, last);
    if (dSq > maxDistSq) {
      maxDistSq = dSq;
      splitIdx = i;
    }
  }

  if (maxDistSq <= epsSq) {
    return [first, last];
  }

  const left = rdpOpenChain(points.slice(0, splitIdx + 1), epsSq);
  const right = rdpOpenChain(points.slice(splitIdx), epsSq);
  return [...left.slice(0, -1), ...right];
}

function decimateMinStep(
  rawPoints: readonly (readonly [number, number])[],
  minStep: number,
): LassoPoint[] {
  const stepSq = minStep * minStep;
  const out: LassoPoint[] = [];
  for (const raw of rawPoints) {
    const pt: LassoPoint = [clamp01(raw[0]), clamp01(raw[1])];
    const prev = out.at(-1);
    if (!prev) {
      out.push(pt);
      continue;
    }
    const du = pt[0] - prev[0];
    const dv = pt[1] - prev[1];
    if (du * du + dv * dv >= stepSq) {
      out.push(pt);
    }
  }
  if (out.length > 3) {
    const first = out[0];
    const last = out[out.length - 1];
    const du = last[0] - first[0];
    const dv = last[1] - first[1];
    if (du * du + dv * dv < stepSq * 0.25) {
      out.pop();
    }
  }
  return out;
}

function uniformSample(points: readonly LassoPoint[], limit: number): LassoPoint[] {
  if (points.length <= limit) return [...points];
  const out: LassoPoint[] = [];
  for (let i = 0; i < limit; i++) {
    const idx = Math.min(points.length - 1, Math.floor((i * points.length) / limit));
    out.push(points[idx]);
  }
  return out;
}

/// Simplifies a closed freeform lasso path into `<= maxPoints` (`<= 128`) normalized `[u, v]`
/// vertices in `[0, 1]` using min-step decimation and antipodal Ramer-Douglas-Peucker simplification.
export function simplifyLassoPoints(
  rawPoints: readonly (readonly [number, number])[],
  maxPoints = MAX_LASSO_POINTS,
  minStep = 0.003,
): LassoPoint[] {
  if (rawPoints.length === 0) return [];
  const cap = Math.max(3, Math.min(MAX_LASSO_POINTS, maxPoints));
  let decimated = decimateMinStep(rawPoints, minStep);
  if (decimated.length < 3 && rawPoints.length >= 3) {
    decimated = decimateMinStep(rawPoints, 0.0005);
  }
  if (decimated.length <= 3) {
    return decimated;
  }

  let farthestIdx = 1;
  let farthestDistSq = -1;
  const anchor = decimated[0];
  for (let i = 1; i < decimated.length; i++) {
    const du = decimated[i][0] - anchor[0];
    const dv = decimated[i][1] - anchor[1];
    const dSq = du * du + dv * dv;
    if (dSq > farthestDistSq) {
      farthestDistSq = dSq;
      farthestIdx = i;
    }
  }

  const chainA = decimated.slice(0, farthestIdx + 1);
  const chainB: LassoPoint[] = [...decimated.slice(farthestIdx), anchor];
  let epsilon = 0.0022;
  let simplified = decimated;

  for (let iter = 0; iter < 16; iter++) {
    const epsSq = epsilon * epsilon;
    const partA = rdpOpenChain(chainA, epsSq);
    const partB = rdpOpenChain(chainB, epsSq);
    const merged = [...partA.slice(0, -1), ...partB.slice(0, -1)];
    if (merged.length < 3) {
      break;
    }
    simplified = merged;
    if (simplified.length <= cap) {
      break;
    }
    epsilon *= 1.35;
  }

  return simplified.length > cap ? uniformSample(simplified, cap) : simplified;
}

export function unitPointsToPolygon1000(
  points: readonly (readonly [number, number])[],
): EditPolygon1000 | null {
  if (points.length < 3) return null;
  const scaled: EditPoint1000[] = [];
  let minX = 1000, maxX = 0, minY = 1000, maxY = 0;

  for (const pt of points) {
    const x = Math.max(0, Math.min(1000, Math.round(clamp01(pt[0]) * 1000)));
    const y = Math.max(0, Math.min(1000, Math.round(clamp01(pt[1]) * 1000)));
    const prev = scaled.at(-1);
    if (prev && prev.x === x && prev.y === y) continue;
    scaled.push({ x, y });
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  }

  if (scaled.length > 3) {
    const first = scaled[0];
    const last = scaled[scaled.length - 1];
    if (first.x === last.x && first.y === last.y) {
      scaled.pop();
    }
  }

  if (scaled.length < 3 || scaled.length > 256 || minX >= maxX || minY >= maxY) {
    return null;
  }
  return { points: scaled };
}

export function parsePolygon1000(item: unknown): EditPolygon1000 | null {
  if (typeof item !== "object" || item === null) return null;
  const rawPts = (item as { points?: unknown }).points;
  if (!Array.isArray(rawPts) || rawPts.length < 3 || rawPts.length > 256) return null;
  const points: EditPoint1000[] = [];
  let minX = 1000, maxX = 0, minY = 1000, maxY = 0;

  for (const raw of rawPts) {
    if (typeof raw !== "object" || raw === null) return null;
    const rx = (raw as { x?: unknown }).x;
    const ry = (raw as { y?: unknown }).y;
    if (typeof rx !== "number" || typeof ry !== "number" || !Number.isFinite(rx) || !Number.isFinite(ry)) {
      return null;
    }
    const x = Math.round(rx);
    const y = Math.round(ry);
    if (x < 0 || x > 1000 || y < 0 || y > 1000) return null;
    points.push({ x, y });
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  }

  if (minX >= maxX || minY >= maxY) return null;
  return { points };
}

export function createLassoRegion(
  id: string,
  rawPoints: readonly (readonly [number, number])[],
  color: RegionColor,
  minSpan = MIN_LASSO_SPAN,
): ColorRegion | null {
  const points = simplifyLassoPoints(rawPoints);
  if (points.length < 3) return null;
  const bounds = lassoBounds(points);
  if (bounds.width < minSpan || bounds.height < minSpan) return null;
  if (!unitPointsToPolygon1000(points)) return null;
  return {
    id,
    color,
    left: bounds.left,
    top: bounds.top,
    width: bounds.width,
    height: bounds.height,
    note: "",
    points,
  };
}

export function translateLassoPoints(
  points: readonly (readonly [number, number])[],
  du: number,
  dv: number,
): LassoPoint[] {
  return points.map(pt => [clamp01(pt[0] + du), clamp01(pt[1] + dv)] as const);
}

export function moveLassoRegion(
  origBounds: UnitBounds,
  origPoints: readonly (readonly [number, number])[],
  nextLeft: number,
  nextTop: number,
  limit: CropBoxLimit | null,
  otherBoxes: readonly UnitBounds[] = [],
): UnitBounds & { readonly points: readonly LassoPoint[] } {
  let minLeft = 0;
  let maxLeft = Math.max(0, 1 - origBounds.width);
  let minTop = 0;
  let maxTop = Math.max(0, 1 - origBounds.height);
  const others = limit ? unionBounds(otherBoxes) : null;
  if (limit && others) {
    const uMin = Math.max(0, others.maxU - limit.maxSpanU);
    const uMax = Math.min(maxLeft, others.minU + limit.maxSpanU - origBounds.width);
    if (uMin <= uMax) {
      minLeft = uMin;
      maxLeft = uMax;
    }
    const vMin = Math.max(0, others.maxV - limit.maxSpanV);
    const vMax = Math.min(maxTop, others.minV + limit.maxSpanV - origBounds.height);
    if (vMin <= vMax) {
      minTop = vMin;
      maxTop = vMax;
    }
  }
  const clampedLeft = clamp01(Math.min(maxLeft, Math.max(minLeft, nextLeft)));
  const clampedTop = clamp01(Math.min(maxTop, Math.max(minTop, nextTop)));
  const du = clampedLeft - origBounds.left;
  const dv = clampedTop - origBounds.top;
  const points = translateLassoPoints(origPoints, du, dv);
  const bounds = lassoBounds(points);
  return { ...bounds, points };
}

export function scaleLassoPointsToBox(
  points: readonly (readonly [number, number])[],
  fromBox: UnitBounds,
  toBox: UnitBounds,
): LassoPoint[] {
  const safeW = fromBox.width > 1e-9 ? fromBox.width : 1;
  const safeH = fromBox.height > 1e-9 ? fromBox.height : 1;
  return points.map(pt => {
    const relU = clamp01((pt[0] - fromBox.left) / safeW);
    const relV = clamp01((pt[1] - fromBox.top) / safeH);
    return [
      clamp01(toBox.left + relU * toBox.width),
      clamp01(toBox.top + relV * toBox.height),
    ] as const;
  });
}

/// Paints a freeform colored lasso polygon onto the interactive stage overlay or `image 2` visual guide.
export function paintLassoRegion(
  cx: CanvasRenderingContext2D,
  lasso: {
    readonly color: RegionColor;
    readonly points: readonly (readonly [number, number])[];
  },
  width: number,
  height: number,
  closed = true,
): void {
  const pts = lasso.points;
  if (pts.length < (closed ? 3 : 2)) return;

  cx.save();
  cx.lineJoin = "round";
  cx.lineCap = "round";
  const strokeWidth = Math.max(3, Math.round(Math.max(width, height) * 0.005));

  if (closed) {
    cx.beginPath();
    cx.moveTo(pts[0][0] * width, pts[0][1] * height);
    for (let i = 1; i < pts.length; i++) {
      cx.lineTo(pts[i][0] * width, pts[i][1] * height);
    }
    cx.closePath();
    cx.fillStyle = lasso.color.fill;
    cx.strokeStyle = lasso.color.stroke;
    cx.lineWidth = strokeWidth;
    cx.fill();
    cx.stroke();
    cx.restore();
    return;
  }

  if (pts.length >= 3) {
    cx.beginPath();
    cx.moveTo(pts[0][0] * width, pts[0][1] * height);
    for (let i = 1; i < pts.length; i++) {
      cx.lineTo(pts[i][0] * width, pts[i][1] * height);
    }
    cx.closePath();
    cx.fillStyle = lasso.color.fill;
    cx.fill();
  }

  cx.beginPath();
  cx.moveTo(pts[0][0] * width, pts[0][1] * height);
  for (let i = 1; i < pts.length; i++) {
    cx.lineTo(pts[i][0] * width, pts[i][1] * height);
  }
  cx.strokeStyle = lasso.color.stroke;
  cx.lineWidth = strokeWidth;
  cx.stroke();

  if (pts.length >= 3) {
    const last = pts[pts.length - 1];
    cx.beginPath();
    cx.setLineDash([5, 4]);
    cx.globalAlpha = 0.72;
    cx.moveTo(last[0] * width, last[1] * height);
    cx.lineTo(pts[0][0] * width, pts[0][1] * height);
    cx.stroke();
  }

  cx.restore();
}

export function collectEditPolygons(
  history: { readonly regions: readonly { readonly points?: readonly (readonly [number, number])[] | null }[] },
): EditPolygon1000[] {
  const out: EditPolygon1000[] = [];
  for (const region of history.regions) {
    if (!isLassoRegion(region)) continue;
    const poly = unitPointsToPolygon1000(region.points);
    if (poly) out.push(poly);
  }
  return out;
}

/// Even-odd ray-cast hit test in `[0, 1]` unit coordinates (plus optional edge tolerance).
export function pointInLasso(
  u: number,
  v: number,
  points: readonly (readonly [number, number])[],
  edgePad = 0.012,
): boolean {
  const n = points.length;
  if (n < 3) return false;
  let inside = false;
  const padSq = edgePad * edgePad;
  let j = n - 1;
  for (let i = 0; i < n; i++) {
    const ax = points[j][0], ay = points[j][1];
    const bx = points[i][0], by = points[i][1];
    if ((ay > v) !== (by > v)) {
      const xInt = ax + ((v - ay) * (bx - ax)) / (by - ay);
      if (u < xInt) inside = !inside;
    }
    if (padSq > 0 && perpDistSq([u, v], [ax, ay], [bx, by]) <= padSq) {
      return true;
    }
    j = i;
  }
  return inside;
}

/// CSS `polygon(...)` clip-path relative to `bounds` for in-flight synthesis shimmer.
export function lassoClipPath(
  bounds: UnitBounds,
  points: readonly (readonly [number, number])[],
): string | undefined {
  if (points.length < 3 || bounds.width <= 1e-6 || bounds.height <= 1e-6) return undefined;
  const coords = points.map(pt => {
    const px = clamp01((pt[0] - bounds.left) / bounds.width) * 100;
    const py = clamp01((pt[1] - bounds.top) / bounds.height) * 100;
    return `${px.toFixed(2)}% ${py.toFixed(2)}%`;
  });
  return `polygon(${coords.join(", ")})`;
}


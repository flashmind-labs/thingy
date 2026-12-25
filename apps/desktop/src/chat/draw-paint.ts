// Paints a drawing's strokes: on the page's paper and in the picture a message carries.
import { outline, PAPER, sentArea, type Stroke } from "./draw-state.ts";

export function paintStroke(cx: CanvasRenderingContext2D, stroke: Stroke) {
  const [first, ...rest] = outline(stroke);
  if (!first) return;
  cx.fillStyle = stroke.tool === "eraser" ? PAPER : stroke.color;
  cx.beginPath();
  cx.moveTo(first[0], first[1]);
  // Curves through the middles, so the edge shows no corners.
  rest.forEach(([x, y], at) => {
    const [nextX, nextY] = rest[at + 1] ?? first;
    cx.quadraticCurveTo(x, y, (x + nextX) / 2, (y + nextY) / 2);
  });
  cx.closePath();
  cx.fill();
}

/// The drawing as a JPEG data URI, cropped to what is drawn and no longer than
/// `side`; null when nothing is.
export function drawingPicture(strokes: readonly Stroke[], side: number): string | null {
  const area = sentArea(strokes);
  if (!area) return null;
  const scale = Math.min(2, side / Math.max(area.width, area.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(area.width * scale);
  canvas.height = Math.round(area.height * scale);
  const cx = canvas.getContext("2d");
  if (!cx) return null;
  cx.fillStyle = PAPER;
  cx.fillRect(0, 0, canvas.width, canvas.height);
  cx.setTransform(scale, 0, 0, scale, -area.x * scale, -area.y * scale);
  for (const stroke of strokes) paintStroke(cx, stroke);
  return canvas.toDataURL("image/jpeg", .9);
}

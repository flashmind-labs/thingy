// Drag-to-select region annotation overlay for the side panel's file and picture viewers.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type RefObject } from "react";
import { pushLayer } from "../ui/escape.ts";
import { commandKey } from "../ui/platform.ts";
import { MAX_IMAGES, PIC_SIDE, attachError, attachPicture, attachedCount } from "./attach.ts";
import { focusAsk } from "./chat.ts";
import { chatAsk } from "./chat-shell.tsx";
import { setAsk } from "./queue.ts";
import { send as sendMessage } from "./runs.ts";
import { columnName } from "./sheet-state.ts";
import {
  fitSize, formatAnnotationMessage, formatCellRange, intersectRect, isSelectionLargeEnough,
  locationLabel, normalizeRect, popoverPosition,
  type AnnotateSource, type CapturedRegion, type Point, type Rect,
} from "./annotate-state.ts";

const POPOVER_SIZE = { width: 300, height: 152 };

interface Props {
  container: RefObject<HTMLDivElement | null>;
  source: AnnotateSource;
  onClose(): void;
}

export function AnnotateOverlay({ container, source, onClose }: Props) {
  const layer = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const drag = useRef<{ pointer: number; start: Point } | null>(null);
  const [box, setBox] = useState<Rect | null>(null);
  const [captured, setCaptured] = useState<CapturedRegion | null>(null);
  const [comment, setComment] = useState("");
  const [notice, setNotice] = useState<string | null>(null);

  // Escape clears an active selection first, then exits annotate mode without closing the panel.
  useEffect(() => pushLayer(() => {
    if (captured) {
      setCaptured(null);
      setBox(null);
      setComment("");
      setNotice(null);
    } else {
      onClose();
    }
  }), [captured, onClose]);

  useLayoutEffect(() => {
    if (captured) input.current?.focus();
  }, [captured]);

  const boundsOf = (): Rect => {
    const el = layer.current;
    return { left: 0, top: 0, width: el?.clientWidth ?? 0, height: el?.clientHeight ?? 0 };
  };

  const localPoint = (event: PointerEvent<HTMLDivElement>): Point => {
    const rect = event.currentTarget.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || event.target !== event.currentTarget) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    const start = localPoint(event);
    drag.current = { pointer: event.pointerId, start };
    setCaptured(null);
    setComment("");
    setNotice(null);
    setBox({ left: start.x, top: start.y, width: 0, height: 0 });
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer !== event.pointerId) return;
    setBox(normalizeRect(drag.current.start, localPoint(event), boundsOf()));
  };

  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer !== event.pointerId) return;
    const start = drag.current.start;
    drag.current = null;
    const rect = normalizeRect(start, localPoint(event), boundsOf());
    if (!isSelectionLargeEnough(rect)) {
      setBox(null);
      return;
    }

    const host = container.current;
    if (!host) { setBox(null); return; }

    const region = captureRegion(host, rect, source);
    if (!region) {
      setBox(null);
      setNotice("Nothing to capture in that area. Try selecting part of the content.");
      return;
    }

    setBox(rect);
    setCaptured(region);
    setNotice(null);
  };

  const onPointerCancel = (event: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer !== event.pointerId) return;
    drag.current = null;
    setBox(null);
  };

  const commit = (mode: "add" | "send") => {
    if (!captured) return;
    if (captured.picture && attachedCount() >= MAX_IMAGES) {
      attachError(`Up to ${MAX_IMAGES} attachments in one message`);
      setNotice(`Up to ${MAX_IMAGES} attachments in one message`);
      return;
    }

    const formatted = formatAnnotationMessage(captured.location, comment);
    if (captured.picture) attachPicture(captured.picture);
    const existing = chatAsk.current?.value ?? "";
    const combined = [existing, formatted].filter(value => value.trim()).join("\n\n");

    onClose();
    if (mode === "send") {
      void sendMessage(combined);
    } else {
      setAsk(combined);
      focusAsk();
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (commandKey(event.nativeEvent) && event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      commit("send");
    }
  };

  const pop = box && captured ? popoverPosition(box, boundsOf(), POPOVER_SIZE) : null;

  return <div
    ref={layer}
    className="cc-ann-layer"
    role="region"
    aria-label="Select region to annotate"
    onPointerDown={onPointerDown}
    onPointerMove={onPointerMove}
    onPointerUp={onPointerUp}
    onPointerCancel={onPointerCancel}
  >
    {!box && <div className="cc-ann-banner" role="status">{notice ?? "Drag to select a region"}</div>}
    {box && <div className="cc-ann-box" style={{ left: box.left, top: box.top, width: box.width, height: box.height }} />}
    {captured && pop && <div
      className="cc-ann-pop"
      style={{ left: pop.x, top: pop.y }}
      onPointerDown={event => event.stopPropagation()}
    >
      <div className="cc-ann-head">
        <span className="cc-ann-loc" title={locationLabel(captured.location)}>{locationLabel(captured.location)}</span>
      </div>
      <textarea
        ref={input}
        className="cc-ann-input"
        rows={2}
        placeholder="Add a comment..."
        aria-label="Annotation comment"
        value={comment}
        onChange={event => setComment(event.target.value)}
        onKeyDown={onKeyDown}
      />
      {notice && <div className="cc-ann-err" role="alert">{notice}</div>}
      <div className="cc-ann-acts">
        <button type="button" className="dbtn" onClick={() => { setCaptured(null); setBox(null); setComment(""); }}>Cancel</button>
        <button type="button" className="dbtn" onClick={() => commit("add")}>Add to message</button>
        <button type="button" className="dbtn pri" onClick={() => commit("send")}>Send</button>
      </div>
    </div>}
  </div>;
}

// ---------- Region capture ----------

/// Captures `selection` (relative to `container`) from the active viewer.
function captureRegion(container: HTMLElement, selection: Rect, source: AnnotateSource): CapturedRegion | null {
  const origin = container.getBoundingClientRect();
  const viewport: Rect = {
    left: origin.left + selection.left,
    top: origin.top + selection.top,
    width: selection.width,
    height: selection.height,
  };

  switch (source.kind) {
    case "pdf": return capturePdf(container, viewport, source.name);
    case "picture": return capturePicture(container, viewport, source.name);
    case "sheet": return captureSheet(container, viewport, source.name);
    case "text": return captureText(container, viewport, source.name);
  }
}

function capturePdf(container: HTMLElement, viewport: Rect, name: string): CapturedRegion | null {
  const canvases = [...container.querySelectorAll<HTMLCanvasElement>(".cc-pdf canvas")];
  const slices: { canvas: HTMLCanvasElement; page: number; src: Rect; dstHeight: number; dstWidth: number }[] = [];

  for (let i = 0; i < canvases.length; i++) {
    const el = canvases[i];
    if (!el.width || !el.height) continue;
    const rect = el.getBoundingClientRect();
    const hit = intersectRect(viewport, { left: rect.left, top: rect.top, width: rect.width, height: rect.height });
    if (!hit || rect.width <= 0 || rect.height <= 0) continue;

    const sx = ((hit.left - rect.left) / rect.width) * el.width;
    const sy = ((hit.top - rect.top) / rect.height) * el.height;
    const sw = (hit.width / rect.width) * el.width;
    const sh = (hit.height / rect.height) * el.height;
    const match = /^Page (\d+)$/.exec(el.getAttribute("aria-label") ?? "");
    const page = match ? Number(match[1]) : i + 1;
    slices.push({ canvas: el, page, src: { left: sx, top: sy, width: sw, height: sh }, dstWidth: sw, dstHeight: sh });
  }

  if (slices.length === 0) return null;

  const gap = 8;
  const totalWidth = Math.max(...slices.map(s => s.dstWidth));
  const totalHeight = slices.reduce((sum, s) => sum + s.dstHeight, 0) + gap * (slices.length - 1);
  const out = fitSize(totalWidth, totalHeight, PIC_SIDE);
  const scale = out.width / Math.max(1, totalWidth);

  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;

  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, canvas.width, canvas.height);

  let y = 0;
  for (const slice of slices) {
    const dw = slice.dstWidth * scale;
    const dh = slice.dstHeight * scale;
    cx.drawImage(slice.canvas, slice.src.left, slice.src.top, slice.src.width, slice.src.height, 0, y, dw, dh);
    y += dh + gap * scale;
  }

  return {
    location: { kind: "pdf", name, pages: slices.map(s => s.page) },
    picture: safeToJpeg(canvas),
  };
}

function capturePicture(container: HTMLElement, viewport: Rect, name: string): CapturedRegion | null {
  const img = container.querySelector<HTMLImageElement>(".cc-beside-picture img");
  if (!img || !img.naturalWidth || !img.naturalHeight) return null;

  const rect = img.getBoundingClientRect();
  const hit = intersectRect(viewport, { left: rect.left, top: rect.top, width: rect.width, height: rect.height });
  if (!hit || rect.width <= 0 || rect.height <= 0) return null;

  const sx = ((hit.left - rect.left) / rect.width) * img.naturalWidth;
  const sy = ((hit.top - rect.top) / rect.height) * img.naturalHeight;
  const sw = (hit.width / rect.width) * img.naturalWidth;
  const sh = (hit.height / rect.height) * img.naturalHeight;
  const out = fitSize(sw, sh, PIC_SIDE);

  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;

  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, canvas.width, canvas.height);
  cx.drawImage(img, sx, sy, sw, sh, 0, 0, canvas.width, canvas.height);

  return {
    location: { kind: "picture", name },
    picture: safeToJpeg(canvas),
  };
}

function captureSheet(container: HTMLElement, viewport: Rect, name: string): CapturedRegion | null {
  const grid = container.querySelector<HTMLElement>(".cc-sheet-grid");
  if (!grid) return null;

  const sheetName = grid.getAttribute("aria-label") ?? "";
  const cells = [...grid.querySelectorAll<HTMLElement>('[role="gridcell"]')];
  const picked: { row: number; col: number; text: string }[] = [];

  for (const cell of cells) {
    const rect = cell.getBoundingClientRect();
    if (!intersectRect(viewport, { left: rect.left, top: rect.top, width: rect.width, height: rect.height })) continue;
    const rowEl = cell.closest<HTMLElement>('[role="row"]');
    const row = Number(rowEl?.getAttribute("aria-rowindex") ?? 0);
    const col = Number(cell.getAttribute("aria-colindex") ?? 0);
    if (row > 0 && col > 0) picked.push({ row, col, text: cell.textContent ?? "" });
  }

  if (picked.length === 0) return null;

  const minRow = Math.min(...picked.map(c => c.row));
  const maxRow = Math.max(...picked.map(c => c.row));
  const minCol = Math.min(...picked.map(c => c.col));
  const maxCol = Math.max(...picked.map(c => c.col));
  const range = formatCellRange(sheetName, minRow, maxRow, minCol, maxCol);
  const picture = renderSheetSnapshot(picked, minRow, maxRow, minCol, maxCol);

  return {
    location: { kind: "sheet", name, sheet: sheetName, range },
    picture,
  };
}

/// Renders the selected spreadsheet cells onto an offscreen canvas as a crisp table image.
function renderSheetSnapshot(
  cells: { row: number; col: number; text: string }[],
  minRow: number,
  maxRow: number,
  minCol: number,
  maxCol: number,
): string | null {
  const byKey = new Map<string, string>();
  for (const c of cells) byKey.set(`${c.row}:${c.col}`, c.text);

  const rowCount = maxRow - minRow + 1;
  const colCount = maxCol - minCol + 1;
  const gutter = 48;
  const colWidth = 120;
  const rowHeight = 26;
  const rawWidth = gutter + colCount * colWidth;
  const rawHeight = (rowCount + 1) * rowHeight;
  const out = fitSize(rawWidth, rawHeight, PIC_SIDE);
  const scale = out.width / rawWidth;

  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;

  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, canvas.width, canvas.height);
  cx.scale(scale, scale);
  cx.font = "12px -apple-system, BlinkMacSystemFont, sans-serif";
  cx.textBaseline = "middle";

  // Header row background
  cx.fillStyle = "#f4f5f7";
  cx.fillRect(0, 0, rawWidth, rowHeight);
  cx.fillRect(0, rowHeight, gutter, rowCount * rowHeight);

  // Column letters
  cx.fillStyle = "#555";
  cx.textAlign = "center";
  for (let c = 0; c < colCount; c++) {
    const x = gutter + c * colWidth;
    cx.fillText(columnName(minCol - 1 + c), x + colWidth / 2, rowHeight / 2);
  }

  // Row numbers and cell values
  for (let r = 0; r < rowCount; r++) {
    const rowNum = minRow + r;
    const y = (r + 1) * rowHeight;
    cx.fillStyle = "#555";
    cx.textAlign = "center";
    cx.fillText(String(rowNum), gutter / 2, y + rowHeight / 2);

    cx.fillStyle = "#111";
    cx.textAlign = "left";
    for (let c = 0; c < colCount; c++) {
      const text = byKey.get(`${rowNum}:${minCol + c}`) ?? "";
      if (!text) continue;
      const x = gutter + c * colWidth;
      cx.save();
      cx.beginPath();
      cx.rect(x + 6, y, colWidth - 12, rowHeight);
      cx.clip();
      cx.fillText(text, x + 6, y + rowHeight / 2);
      cx.restore();
    }
  }

  // Grid lines
  cx.strokeStyle = "#d8dce2";
  cx.lineWidth = 1;
  for (let r = 0; r <= rowCount + 1; r++) {
    const y = r * rowHeight + 0.5;
    cx.beginPath(); cx.moveTo(0, y); cx.lineTo(rawWidth, y); cx.stroke();
  }
  for (let c = 0; c <= colCount; c++) {
    const x = (c === 0 ? gutter : gutter + c * colWidth) + 0.5;
    cx.beginPath(); cx.moveTo(x, 0); cx.lineTo(x, rawHeight); cx.stroke();
  }

  return safeToJpeg(canvas);
}

function captureText(container: HTMLElement, viewport: Rect, name: string): CapturedRegion | null {
  const root = container.querySelector<HTMLElement>(".cc-beside-md, .cc-beside-text");
  if (!root) return null;

  const lines: string[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null;
  while ((node = walker.nextNode())) {
    const text = node.textContent ?? "";
    if (!text.trim()) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    const rects = [...range.getClientRects()];
    if (rects.some(r => intersectRect(viewport, { left: r.left, top: r.top, width: r.width, height: r.height }))) {
      lines.push(text.trim());
    }
  }

  const excerpt = lines.join("\n").trim();
  if (!excerpt) return null;

  return {
    location: { kind: "text", name, excerpt },
    picture: null,
  };
}

function safeToJpeg(canvas: HTMLCanvasElement): string | null {
  try {
    return canvas.toDataURL("image/jpeg", 0.9);
  } catch {
    return null;
  }
}

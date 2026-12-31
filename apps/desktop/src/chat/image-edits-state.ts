// Iterative image editing state: version chains, color-coded region boxes, brush highlights,
// connected edit model choices, and positive dual-image prompt formatting.
import { getStroke } from "perfect-freehand";
import { createStore } from "zustand";
import type { ListedMediaModel } from "../settings/models-state.ts";
import { MOBILE } from "../ui/platform.ts";
import type { Rect } from "./annotate-state.ts";
import type { PicFile, ViewerPic } from "./media.ts";
import { mediaServiceKeyForId } from "./model-state.ts";

// ---------- Wire lineage ----------

export type ImageInputRef =
  | { kind: "attached"; index: number }
  | { kind: "file_id"; id: string };

export interface GeneratedMeta {
  costUsd: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  totalTokens: number | null;
  prompt: string;
  model: string;
  lockedPixels: boolean;
  sources: readonly ImageInputRef[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function optNonNegInt(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value >= 0
    ? Math.round(value)
    : null;
}

/// Narrows raw `SentImage.generated` data from Rust at the boundary.
export function parseGeneratedMeta(raw: unknown): GeneratedMeta | null {
  if (!isRecord(raw)) return null;
  const prompt = typeof raw.prompt === "string" ? raw.prompt : "";
  const model = typeof raw.model === "string" ? raw.model : "";
  const lockedPixels = raw.locked_pixels === true;
  const sources: ImageInputRef[] = [];

  if (Array.isArray(raw.sources)) {
    for (const item of raw.sources) {
      if (!isRecord(item)) continue;
      if (typeof item.attached === "number" && Number.isInteger(item.attached) && item.attached >= 1) {
        sources.push({ kind: "attached", index: item.attached });
      } else if (typeof item.file_id === "string" && item.file_id.length > 0) {
        sources.push({ kind: "file_id", id: item.file_id });
      }
    }
  }

  const costUsd = typeof raw.cost_usd === "string" && /^\d+(?:\.\d+)?$/.test(raw.cost_usd)
    ? raw.cost_usd : null;
  const inputTokens = optNonNegInt(raw.input_tokens);
  const outputTokens = optNonNegInt(raw.output_tokens);
  const rawTotal = optNonNegInt(raw.total_tokens);
  const totalTokens = rawTotal !== null
    ? rawTotal
    : (inputTokens !== null || outputTokens !== null
      ? (inputTokens ?? 0) + (outputTokens ?? 0)
      : null);
  return {
    prompt,
    model,
    lockedPixels,
    sources,
    costUsd,
    inputTokens,
    outputTokens,
    totalTokens,
  };
}

// ---------- Iteration chains ----------

export type ChatPictureEntry =
  | {
      kind: "user";
      fileId: string | null;
      url: string | null;
      mime: string;
      place: number;
      turnIndex: number;
      prompt: string;
      isGuideAttachment: boolean;
    }
  | {
      kind: "generated";
      costUsd: string | null;
      inputTokens: number | null;
      outputTokens: number | null;
      totalTokens: number | null;
      file: PicFile;
      caption: string;
      turnIndex: number;
      prompt: string;
      model: string;
      lockedPixels: boolean;
      sources: readonly ImageInputRef[];
    };

export interface ImageIteration {
  costUsd: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  totalTokens: number | null;
  key: string;
  step: number;
  badge: string;
  name: string;
  prompt: string;
  model: string | null;
  lockedPixels: boolean;
  parentKey: string | null;
  fileId: string | null;
  viewerPic: ViewerPic;
}

export interface IterationGroup {
  rootKey: string;
  iterations: readonly ImageIteration[];
}

export interface IterationAnalysis {
  groups: readonly IterationGroup[];
  guideKeys: ReadonlySet<string>;
}

export function entryNodeKey(entry: ChatPictureEntry): string {
  if (entry.kind === "generated") return `file:${entry.file.id}`;
  return entry.fileId !== null ? `file:${entry.fileId}` : `turn:${entry.turnIndex}:pic:${entry.place}`;
}

export function userPictureKey(fileId: string | null, turnIndex: number, place: number): string {
  return fileId !== null ? `file:${fileId}` : `turn:${turnIndex}:pic:${place}`;
}

/// Groups a chat's pictures into chronological editing chains, linking each `image_gen`
/// result back to the user picture or earlier iteration it modified, and identifying
/// temporary color-marked guide attachments so chat does not render them as photos.
export function analyzeIterations(entries: readonly ChatPictureEntry[]): IterationAnalysis {
  const byKey = new Map<string, ChatPictureEntry>();
  const parentOf = new Map<string, string | null>();
  const guideKeys = new Set<string>();
  const orderedKeys: string[] = [];

  let currentUserTurn = -1;
  let latestUserByPlace = new Map<number, string>();
  let pendingUserByPlace = new Map<number, string>();

  for (const entry of entries) {
    const key = entryNodeKey(entry);
    if (byKey.has(key)) continue;
    byKey.set(key, entry);
    orderedKeys.push(key);

    if (entry.kind === "user") {
      if (entry.turnIndex !== currentUserTurn) {
        currentUserTurn = entry.turnIndex;
        pendingUserByPlace = new Map<number, string>();
      }

      pendingUserByPlace.set(entry.place, key);
      latestUserByPlace = pendingUserByPlace;
      parentOf.set(key, null);
      if (entry.isGuideAttachment) guideKeys.add(key);
      continue;
    }

    const resolved: { ref: ImageInputRef; targetKey: string }[] = [];
    for (const ref of entry.sources) {
      if (ref.kind === "file_id") {
        const candidate = `file:${ref.id}`;
        if (byKey.has(candidate) && candidate !== key) {
          resolved.push({ ref, targetKey: candidate });
        }
      } else {
        const candidate = latestUserByPlace.get(ref.index) ?? null;
        if (candidate !== null && byKey.has(candidate) && candidate !== key) {
          resolved.push({ ref, targetKey: candidate });
        }
      }
    }

    const primary = resolved[0] ?? null;
    parentOf.set(key, primary ? primary.targetKey : null);

    // When `image 1` is an existing `file_id` and `image 2` is an attached guide copy,
    // mark `image 2` as a guide so it stays hidden from chat cards and version strips.
    if (primary && primary.ref.kind === "file_id") {
      for (const extra of resolved.slice(1)) {
        if (extra.ref.kind === "attached") guideKeys.add(extra.targetKey);
      }
    }
  }

  const rootOf = (start: string): string => {
    let cursor = start;
    const seen = new Set<string>([cursor]);

    while (true) {
      const next = parentOf.get(cursor) ?? null;
      if (next === null || seen.has(next)) return cursor;
      seen.add(next);
      cursor = next;
    }
  };

  const buckets = new Map<string, string[]>();
  for (const key of orderedKeys) {
    if (guideKeys.has(key)) continue;
    const root = rootOf(key);
    const list = buckets.get(root);
    if (list) list.push(key);
    else buckets.set(root, [key]);
  }

  const groups: IterationGroup[] = [];
  for (const [rootKey, keys] of buckets) {
    const rootEntry = byKey.get(rootKey);
    const startsFromUser = rootEntry?.kind === "user";

    const iterations: ImageIteration[] = keys.flatMap((key, step): ImageIteration[] => {
      const entry = byKey.get(key);
      if (!entry) return [];
      const parentKey = parentOf.get(key) ?? null;
      const badge = startsFromUser
        ? (step === 0 ? "Original" : `v${step}`)
        : `v${step + 1}`;

      if (entry.kind === "user") {
        const name = `picture-${entry.place}`;
        const viewerPic: ViewerPic = entry.fileId !== null
          ? { file: { id: entry.fileId, name, mime: entry.mime } }
          : { url: entry.url ?? "", saves: true, name };
        return [{
          key,
          step,
          badge,
          name: "Original picture",
          prompt: entry.prompt,
          costUsd: null,
          inputTokens: null,
          outputTokens: null,
          totalTokens: null,
          model: null,
          lockedPixels: false,
          parentKey,
          fileId: entry.fileId,
          viewerPic,
        }];
      }

      return [{
        key,
        step,
        badge,
        name: entry.file.name,
        prompt: entry.prompt,
        costUsd: entry.costUsd,
        inputTokens: entry.inputTokens,
        outputTokens: entry.outputTokens,
        totalTokens: entry.totalTokens,
        model: entry.model || null,
        lockedPixels: entry.lockedPixels,
        parentKey,
        fileId: entry.file.id,
        viewerPic: {
          file: entry.file,
          caption: entry.caption || entry.prompt,
        },
      }];
    });

    if (iterations.length > 0) {
      groups.push({ rootKey, iterations });
    }
  }

  return { groups, guideKeys };
}

export function buildIterationGroups(entries: readonly ChatPictureEntry[]): readonly IterationGroup[] {
  return analyzeIterations(entries).groups;
}

export function findIterationByKey(
  groups: readonly IterationGroup[],
  key: string,
): { group: IterationGroup; index: number } | null {
  for (const group of groups) {
    const index = group.iterations.findIndex(item => item.key === key);
    if (index >= 0) return { group, index };
  }

  return null;
}

export function findIterationForPic(
  groups: readonly IterationGroup[],
  pic: ViewerPic,
): { group: IterationGroup; index: number } | null {
  if (pic.file) return findIterationByKey(groups, `file:${pic.file.id}`);

  for (const group of groups) {
    const index = group.iterations.findIndex(
      item => !item.viewerPic.file && item.viewerPic.url === pic.url,
    );
    if (index >= 0) return { group, index };
  }

  return null;
}

/// Short model display name from `service:vendor/model`.
export function shortModelLabel(model: string | null): string | null {
  if (!model) return null;
  const afterColon = model.includes(":") ? model.slice(model.indexOf(":") + 1) : model;
  const parts = afterColon.split("/");
  if (parts.length >= 2 && parts[parts.length - 1] === "edit") {
    return `${parts[parts.length - 2]}/edit`;
  }

  return parts[parts.length - 1] || model;
}

export function formatUsdCost(costUsd: string | null): string | null {
  if (!costUsd) return null;
  const num = Number(costUsd);
  if (!Number.isFinite(num) || num < 0) return null;
  if (num === 0) return "$0";
  if (num >= 0.1) return `$${num.toFixed(2)}`;
  if (num >= 0.01) {
    return `$${num.toFixed(3).replace(/0$/, "")}`;
  }
  return `$${num.toFixed(4).replace(/0+$/, "").replace(/\.$/, "")}`;
}

export function formatTokenCount(tokens: number | null, compact = false): string | null {
  if (tokens === null || !Number.isFinite(tokens) || tokens <= 0) return null;
  if (compact && tokens >= 1000) {
    const k = tokens / 1000;
    const formatted = k >= 10 ? Math.round(k).toString() : k.toFixed(1).replace(/\.0$/, "");
    return `${formatted}k tok`;
  }
  return `${Math.round(tokens).toLocaleString("en-US")} tok`;
}

export interface FormattedImageUsage {
  readonly tokensText: string | null;
  readonly costText: string | null;
  readonly title: string;
}

export function formatImageUsage(
  meta: {
    costUsd: string | null;
    totalTokens: number | null;
    inputTokens?: number | null;
    outputTokens?: number | null;
  } | null,
  compact = false,
): FormattedImageUsage | null {
  if (!meta) return null;
  const tokensText = formatTokenCount(meta.totalTokens, compact);
  const costText = formatUsdCost(meta.costUsd);
  if (!tokensText && !costText) return null;

  const details: string[] = [];
  if (typeof meta.inputTokens === "number" && meta.inputTokens > 0) {
    details.push(`Input: ${meta.inputTokens.toLocaleString("en-US")} tok`);
  }
  if (typeof meta.outputTokens === "number" && meta.outputTokens > 0) {
    details.push(`Output: ${meta.outputTokens.toLocaleString("en-US")} tok`);
  }
  if (typeof meta.totalTokens === "number" && meta.totalTokens > 0 && details.length === 0) {
    details.push(`Total: ${meta.totalTokens.toLocaleString("en-US")} tok`);
  }
  if (meta.costUsd) {
    details.push(`Cost: $${meta.costUsd}`);
  }
  return {
    tokensText,
    costText,
    title: details.join(" · "),
  };
}

/// Extracts a concise human-readable description from a Set-of-Mark or whole-image `image_gen` prompt.
export function summarizeEditPrompt(prompt: string): string {
  const lines = prompt
    .split("\n")
    .map(line => line.trim())
    .filter(Boolean);
  if (lines.length === 0) return "";

  const extracted: string[] = [];
  for (const line of lines) {
    if (/^(?:Use image 1|Do not copy|Keep (?:everything|all unrequested)|Edit\s+@\S+$)/i.test(line)) {
      continue;
    }
    const wholeMatch = /^Edit image 1:\s*(.+)$/i.exec(line);
    if (wholeMatch) {
      extracted.push(wholeMatch[1].trim());
      continue;
    }
    const insideMatch = /^-\s*Inside the\s+([a-z]+)\s+(?:box|highlight)\s+in image 2(?:\s*\[[^\]]*\])?:\s*(.+)$/i.exec(line);
    if (insideMatch) {
      const colorWord = insideMatch[1];
      const color = REGION_COLORS.find(c => c.promptWord.toLowerCase() === colorWord.toLowerCase());
      const prefix = color ? `${color.label}: ` : "";
      extracted.push(`${prefix}${insideMatch[2].trim()}`);
      continue;
    }
    const userBoxMatch = /^-\s*([A-Za-z]+)\s+(?:box|highlight):\s*(.+)$/i.exec(line);
    if (userBoxMatch) {
      extracted.push(`${userBoxMatch[1]}: ${userBoxMatch[2].trim()}`);
      continue;
    }
    extracted.push(line);
  }

  if (extracted.length === 0) {
    return lines[0].replace(/^Use image 1[^.;]*[.;]\s*/i, "").trim() || lines[0];
  }
  if (extracted.length === 1) {
    return extracted[0].replace(/^[A-Za-z]+:\s*/, "") || extracted[0];
  }
  return extracted.join(" · ");
}

// ---------- Color-coded region boxes & brush highlights ----------

export type EditMarkTool = "region" | "brush" | "eraser";

export type EditScope = "full" | "lock" | "crop";

export type ResizeDir = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

export const RESIZE_DIRS: readonly ResizeDir[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

export type RegionColorId = "red" | "blue" | "green" | "yellow";

export interface RegionColor {
  readonly id: RegionColorId;
  readonly label: string;
  readonly promptWord: string;
  readonly stroke: string;
  readonly fill: string;
}

/// High-contrast colors recommended by Qwen-Image-Edit and FLUX.2 visual grounding guides.
export const REGION_COLORS: readonly RegionColor[] = [
  { id: "red", label: "Red", promptWord: "red", stroke: "#ff4d4f", fill: "rgba(255, 77, 79, 0.20)" },
  { id: "blue", label: "Blue", promptWord: "blue", stroke: "#339af0", fill: "rgba(51, 154, 240, 0.20)" },
  { id: "green", label: "Green", promptWord: "green", stroke: "#40c057", fill: "rgba(64, 192, 87, 0.20)" },
  { id: "yellow", label: "Amber", promptWord: "yellow", stroke: "#fab005", fill: "rgba(250, 176, 5, 0.24)" },
];

export interface ColorRegion {
  readonly id: string;
  readonly color: RegionColor;
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
  readonly note: string;
}

export const DEFAULT_POINT_SPAN = 0.16;

export function nextRegionColor(regions: readonly ColorRegion[]): RegionColor {
  for (const color of REGION_COLORS) {
    if (!regions.some(region => region.color.id === color.id)) return color;
  }

  return REGION_COLORS[regions.length % REGION_COLORS.length];
}

export function cycleRegionColor(current: RegionColor): RegionColor {
  const index = REGION_COLORS.findIndex(item => item.id === current.id);
  return REGION_COLORS[(index + 1) % REGION_COLORS.length];
}

export function clampUnit(value: number): number {
  return Math.max(0, Math.min(1, value));
}

export function resizeUnitBox(
  orig: { left: number; top: number; width: number; height: number },
  dir: ResizeDir,
  u: number,
  v: number,
  minSpan: number,
): { left: number; top: number; width: number; height: number } {
  const origRight = orig.left + orig.width;
  const origBottom = orig.top + orig.height;
  let left = orig.left;
  let top = orig.top;
  let width = orig.width;
  let height = orig.height;

  if (dir.includes("w")) {
    left = clampUnit(Math.min(origRight - minSpan, u));
    width = origRight - left;
  } else if (dir.includes("e")) {
    const right = clampUnit(Math.max(orig.left + minSpan, u));
    width = right - orig.left;
  }

  if (dir.includes("n")) {
    top = clampUnit(Math.min(origBottom - minSpan, v));
    height = origBottom - top;
  } else if (dir.includes("s")) {
    const bottom = clampUnit(Math.max(orig.top + minSpan, v));
    height = bottom - orig.top;
  }

  return { left, top, width, height };
}

/// Creates a default-sized region box centered on a single click `(u, v)` in `[0, 1]`.
export function createPointRegion(
  id: string,
  u: number,
  v: number,
  color: RegionColor,
  span = DEFAULT_POINT_SPAN,
): ColorRegion {
  const size = Math.max(0.06, Math.min(0.5, span));
  const left = clampUnit(Math.min(1 - size, Math.max(0, u - size / 2)));
  const top = clampUnit(Math.min(1 - size, Math.max(0, v - size / 2)));
  return {
    id,
    color,
    left,
    top,
    width: size,
    height: size,
    note: "",
  };
}

export const HIGHLIGHT_SIZES = [
  { name: "Fine", ratio: 0.018, dot: 5 },
  { name: "Medium", ratio: 0.036, dot: 9 },
  { name: "Wide", ratio: 0.064, dot: 14 },
] as const;

/// Normalized `[u, v, pressure]` inside `[0, 1]` of the image's width and height.
export type HighlightPoint = readonly [u: number, v: number, pressure: number];

export type HighlightMark =
  | {
      kind: "brush";
      color: RegionColor;
      sizeRatio: number;
      pressed: boolean;
      points: readonly HighlightPoint[];
    }
  | {
      kind: "box";
      color: RegionColor;
      left: number;
      top: number;
      width: number;
      height: number;
    };

export interface HighlightSnapshot {
  readonly regions: readonly ColorRegion[];
  readonly marks: readonly HighlightMark[];
  readonly brushNotes: Partial<Record<RegionColorId, string>>;
}

export interface HighlightHistory {
  regions: readonly ColorRegion[];
  marks: readonly HighlightMark[];
  brushNotes: Partial<Record<RegionColorId, string>>;
  past: readonly HighlightSnapshot[];
  future: readonly HighlightSnapshot[];
}

export const EMPTY_HIGHLIGHTS: HighlightHistory = {
  regions: [],
  marks: [],
  brushNotes: {},
  past: [],
  future: [],
};

export function snapshotOf(history: HighlightHistory): HighlightSnapshot {
  return {
    regions: history.regions,
    marks: history.marks,
    brushNotes: history.brushNotes,
  };
}

function pushSnapshot(history: HighlightHistory): readonly HighlightSnapshot[] {
  return [...history.past, snapshotOf(history)];
}

export function recordHighlightSnapshot(
  history: HighlightHistory,
  snapshot: HighlightSnapshot,
): HighlightHistory {
  if (
    history.regions === snapshot.regions
    && history.marks === snapshot.marks
    && history.brushNotes === snapshot.brushNotes
  ) {
    return history;
  }

  return {
    ...history,
    past: [...history.past, snapshot],
    future: [],
  };
}

export function addColorRegion(history: HighlightHistory, region: ColorRegion): HighlightHistory {
  return {
    ...history,
    regions: [...history.regions, region],
    past: pushSnapshot(history),
    future: [],
  };
}

export function updateColorRegion(
  history: HighlightHistory,
  id: string,
  patch: Partial<Pick<ColorRegion, "left" | "top" | "width" | "height" | "note" | "color">>,
  recordUndo = false,
): HighlightHistory {
  const next = history.regions.map(region => region.id === id ? { ...region, ...patch } : region);
  return {
    ...history,
    regions: next,
    past: recordUndo ? pushSnapshot(history) : history.past,
    future: recordUndo ? [] : history.future,
  };
}

export function removeColorRegion(history: HighlightHistory, id: string): HighlightHistory {
  if (!history.regions.some(region => region.id === id)) return history;
  return {
    ...history,
    regions: history.regions.filter(region => region.id !== id),
    past: pushSnapshot(history),
    future: [],
  };
}

export function addHighlightMark(history: HighlightHistory, mark: HighlightMark): HighlightHistory {
  return {
    ...history,
    marks: [...history.marks, mark],
    past: pushSnapshot(history),
    future: [],
  };
}

export function distinctBrushColors(marks: readonly HighlightMark[]): RegionColor[] {
  const seen = new Set<RegionColorId>();
  const colors: RegionColor[] = [];

  for (const mark of marks) {
    if (mark.kind === "brush" && !seen.has(mark.color.id)) {
      seen.add(mark.color.id);
      colors.push(mark.color);
    }
  }

  return colors;
}

export function updateBrushNote(
  history: HighlightHistory,
  colorId: RegionColorId,
  note: string,
): HighlightHistory {
  return {
    ...history,
    brushNotes: { ...history.brushNotes, [colorId]: note },
  };
}

export function removeBrushColor(
  history: HighlightHistory,
  colorId: RegionColorId,
): HighlightHistory {
  if (!history.marks.some(mark => mark.kind === "brush" && mark.color.id === colorId)) {
    return history;
  }

  const nextNotes = { ...history.brushNotes };
  delete nextNotes[colorId];
  return {
    ...history,
    marks: history.marks.filter(mark => !(mark.kind === "brush" && mark.color.id === colorId)),
    brushNotes: nextNotes,
    past: pushSnapshot(history),
    future: [],
  };
}

function distSqToSegment(
  px: number,
  py: number,
  ax: number,
  ay: number,
  bx: number,
  by: number,
): number {
  const dx = bx - ax;
  const dy = by - ay;
  const lenSq = dx * dx + dy * dy;
  if (lenSq <= 1e-9) return (px - ax) * (px - ax) + (py - ay) * (py - ay);
  const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lenSq));
  const cx = ax + t * dx;
  const cy = ay + t * dy;
  return (px - cx) * (px - cx) + (py - cy) * (py - cy);
}

function densifyBrushPoints(points: readonly HighlightPoint[], maxStep = 0.01): HighlightPoint[] {
  if (points.length <= 1) return [...points];
  const out: HighlightPoint[] = [points[0]];

  for (let i = 1; i < points.length; i++) {
    const prev = points[i - 1];
    const curr = points[i];
    const dist = Math.hypot(curr[0] - prev[0], curr[1] - prev[1]);
    const steps = Math.max(1, Math.ceil(dist / maxStep));
    for (let s = 1; s <= steps; s++) {
      const t = s / steps;
      out.push([
        prev[0] + (curr[0] - prev[0]) * t,
        prev[1] + (curr[1] - prev[1]) * t,
        prev[2] + (curr[2] - prev[2]) * t,
      ]);
    }
  }

  return out;
}

/// Erases brush stroke segments touched by `[from, to]` within `eraserRadius` in unit coordinates.
export function trimMarksWithEraser(
  marks: readonly HighlightMark[],
  from: HighlightPoint,
  to: HighlightPoint,
  eraserRadius: number,
): { marks: readonly HighlightMark[]; changed: boolean } {
  let changed = false;
  const nextMarks: HighlightMark[] = [];

  for (const mark of marks) {
    if (mark.kind !== "brush") {
      nextMarks.push(mark);
      continue;
    }

    const radius = eraserRadius + mark.sizeRatio * 0.45;
    const radiusSq = radius * radius;
    const dense = densifyBrushPoints(mark.points);
    const hits = dense.map(([u, v]) => distSqToSegment(u, v, from[0], from[1], to[0], to[1]) <= radiusSq);

    if (!hits.some(Boolean)) {
      nextMarks.push(mark);
      continue;
    }

    changed = true;
    const minRun = dense.length > 1 ? 2 : 1;
    let run: HighlightPoint[] = [];
    for (let i = 0; i < dense.length; i++) {
      if (!hits[i]) {
        run.push(dense[i]);
      } else if (run.length > 0) {
        if (run.length >= minRun) nextMarks.push({ ...mark, points: run });
        run = [];
      }
    }

    if (run.length >= minRun) {
      nextMarks.push({ ...mark, points: run });
    }
  }

  return { marks: changed ? nextMarks : marks, changed };
}

export function undoHighlight(history: HighlightHistory): HighlightHistory {
  const previous = history.past.at(-1);
  if (!previous) return history;
  return {
    regions: previous.regions,
    marks: previous.marks,
    brushNotes: previous.brushNotes,
    past: history.past.slice(0, -1),
    future: [snapshotOf(history), ...history.future],
  };
}

export function redoHighlight(history: HighlightHistory): HighlightHistory {
  const [next, ...rest] = history.future;
  if (!next) return history;
  return {
    regions: next.regions,
    marks: next.marks,
    brushNotes: next.brushNotes,
    past: pushSnapshot(history),
    future: rest,
  };
}

export function clearHighlights(history: HighlightHistory): HighlightHistory {
  if (history.regions.length === 0 && history.marks.length === 0) return history;
  return {
    regions: [],
    marks: [],
    brushNotes: {},
    past: pushSnapshot(history),
    future: [],
  };
}

export function hasAnyAnnotations(history: HighlightHistory): boolean {
  return history.regions.length > 0 || history.marks.length > 0;
}

/// Fitted `object-fit: contain` rectangle of an image inside a stage of `stageWidth` x `stageHeight`.
export function imageContainBox(
  stageWidth: number,
  stageHeight: number,
  naturalWidth: number,
  naturalHeight: number,
): Rect | null {
  if (stageWidth <= 0 || stageHeight <= 0 || naturalWidth <= 0 || naturalHeight <= 0) return null;
  const scale = Math.min(stageWidth / naturalWidth, stageHeight / naturalHeight);
  const width = naturalWidth * scale;
  const height = naturalHeight * scale;
  return {
    left: (stageWidth - width) / 2,
    top: (stageHeight - height) / 2,
    width,
    height,
  };
}

/// Normalized rectangle from two `[u, v]` corners in `[0, 1]`.
export function normalizeUnitBox(
  start: readonly [number, number],
  end: readonly [number, number],
): { left: number; top: number; width: number; height: number } {
  const x1 = clampUnit(start[0]), x2 = clampUnit(end[0]);
  const y1 = clampUnit(start[1]), y2 = clampUnit(end[1]);
  return {
    left: Math.min(x1, x2),
    top: Math.min(y1, y2),
    width: Math.abs(x2 - x1),
    height: Math.abs(y2 - y1),
  };
}

/// Smooth outline polygon for `mark` scaled onto a surface of `width` x `height` pixels.
export function brushOutline(
  mark: Extract<HighlightMark, { kind: "brush" }>,
  width: number,
  height: number,
): number[][] {
  const size = Math.max(4, mark.sizeRatio * Math.max(width, height));
  return getStroke(
    mark.points.map(([u, v, pressure]) => [u * width, v * height, pressure]),
    {
      size,
      thinning: 0.2,
      smoothing: 0.5,
      streamline: 0.4,
      simulatePressure: !mark.pressed,
      last: true,
    },
  );
}

// ---------- Normalized 0..1000 bounding boxes (Gemini & server pixel-lock) ----------

export interface EditBox1000 {
  readonly ymin: number;
  readonly xmin: number;
  readonly ymax: number;
  readonly xmax: number;
}

export function unitRectToBox1000(rect: {
  left: number;
  top: number;
  width: number;
  height: number;
}): EditBox1000 | null {
  const xmin = Math.max(0, Math.min(999, Math.round(clampUnit(rect.left) * 1000)));
  const ymin = Math.max(0, Math.min(999, Math.round(clampUnit(rect.top) * 1000)));
  const xmax = Math.max(xmin + 1, Math.min(1000, Math.round(clampUnit(rect.left + rect.width) * 1000)));
  const ymax = Math.max(ymin + 1, Math.min(1000, Math.round(clampUnit(rect.top + rect.height) * 1000)));
  if (xmin >= xmax || ymin >= ymax) return null;
  return { ymin, xmin, ymax, xmax };
}

function brushMarkToBox1000(mark: Extract<HighlightMark, { kind: "brush" }>): EditBox1000 | null {
  if (mark.points.length === 0) return null;
  const pad = mark.sizeRatio * 0.75;
  let minU = 1, minV = 1, maxU = 0, maxV = 0;

  for (const [u, v] of mark.points) {
    if (u < minU) minU = u;
    if (v < minV) minV = v;
    if (u > maxU) maxU = u;
    if (v > maxV) maxV = v;
  }

  return unitRectToBox1000({
    left: clampUnit(minU - pad),
    top: clampUnit(minV - pad),
    width: clampUnit(maxU + pad) - clampUnit(minU - pad),
    height: clampUnit(maxV + pad) - clampUnit(minV - pad),
  });
}

export const MAX_EDIT_BOXES = 16;

export function collectEditBoxes(history: HighlightHistory): EditBox1000[] {
  const out: EditBox1000[] = [];

  for (const region of history.regions) {
    const box = unitRectToBox1000(region);
    if (box) out.push(box);
  }

  for (const mark of history.marks) {
    const box = mark.kind === "box" ? unitRectToBox1000(mark) : brushMarkToBox1000(mark);
    if (box) out.push(box);
  }

  return out;
}

// ---------- Connected image edit models ----------

export interface ImageEditModelOption {
  readonly id: string;
  readonly label: string;
  readonly service: string;
}

export const CUSTOM_MODEL_PICK = "__custom__";

const CURATED_EDIT_MODELS: readonly {
  serviceKey: "fal" | "venice" | "openrouter" | "google" | "open_ai" | "kling";
  id: string;
  label: string;
  service: string;
}[] = [
  { serviceKey: "fal", id: "fal:alibaba/qwen-image-3.5/edit", label: "Qwen-Image-3.5", service: "fal" },
  { serviceKey: "venice", id: "venice:qwen-image-3-5-edit", label: "Qwen-Image-3.5", service: "Venice" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3", label: "Qwen-Image-3", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3-pro", label: "Qwen-Image-3 Pro", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:google/gemini-nano-banana-3", label: "Nano Banana 3", service: "OpenRouter" },
  { serviceKey: "google", id: "google:gemini-nano-banana-3", label: "Nano Banana 3", service: "Google AI" },
  { serviceKey: "fal", id: "fal:fal-ai/flux-2/edit", label: "FLUX.2 Edit", service: "fal" },
  { serviceKey: "venice", id: "venice:flux-3-1-image-fast-edit", label: "FLUX 3.1 Edit", service: "Venice" },
  { serviceKey: "openrouter", id: "openrouter:black-forest-labs/flux-3-1-image", label: "FLUX 3.1", service: "OpenRouter" },
  { serviceKey: "open_ai", id: "openai:gpt-image-2.6-flare", label: "GPT-Image 2.6", service: "OpenAI" },
  { serviceKey: "openrouter", id: "openrouter:openai/gpt-image-2.5-flare", label: "GPT-Image 2.5", service: "OpenRouter" },
  { serviceKey: "kling", id: "kling:kling-4.0", label: "Kling 4.0", service: "Kling" },
];

/// Lists `service:model` edit choices backed by keys connected on the server, newest
/// release first, falling back to curated defaults only for services without live catalog rows.
export function availableEditModels(
  openrouterConnected: boolean | null,
  configuredKeys: ReadonlySet<string> | null,
  mediaModels: readonly ListedMediaModel[] = [],
): readonly ImageEditModelOption[] {
  const unknownStatus = openrouterConnected === null && configuredKeys === null;
  const serviceAllowed = (serviceKey: string): boolean => {
    if (unknownStatus) return true;
    if (serviceKey === "openrouter") return openrouterConnected === true;
    return configuredKeys?.has(serviceKey) === true;
  };

  const liveServices = new Set<string>();
  const byEditId = new Map<string, { option: ImageEditModelOption; created: number; directEdit: boolean }>();

  for (const entry of mediaModels) {
    if (entry.kind !== "image") continue;
    const serviceKey = mediaServiceKeyForId(entry.id);
    if (!serviceKey) continue;
    liveServices.add(serviceKey);
    const editId = entry.from_image_id ?? null;
    if (!editId || !serviceAllowed(serviceKey)) continue;

    const created = entry.created ?? 0;
    const directEdit = entry.from_text === false || entry.id === editId;
    const prev = byEditId.get(editId);
    if (!prev || (directEdit && !prev.directEdit) || (directEdit === prev.directEdit && created > prev.created)) {
      byEditId.set(editId, {
        option: { id: editId, label: entry.label, service: entry.service },
        created,
        directEdit,
      });
    }
  }

  const live = [...byEditId.values()]
    .sort((a, b) => b.created - a.created)
    .map(entry => entry.option);

  const fallbacks = CURATED_EDIT_MODELS
    .filter(item => !liveServices.has(item.serviceKey) && serviceAllowed(item.serviceKey))
    .map(({ id, label, service }) => ({ id, label, service }));

  return [...live, ...fallbacks];
}

// ---------- Positive Set-of-Mark prompt preparation ----------

const ATTACHED_BASE = "the first attached image";
const GUIDE_PROMPT_MARKER = "image 2 to locate the colored";

/// A stored picture is referenced by ID. An unsent original precedes its guide.
export function guideAttachmentPlace(promptText: string): number | null {
  if (!promptText.includes(GUIDE_PROMPT_MARKER)) return null;
  return promptText.includes(`Use image 1 (${ATTACHED_BASE})`) ? 2 : 1;
}

export const EDIT_RESOLUTIONS = ["1K", "2K", "4K"] as const;
export type EditResolution = typeof EDIT_RESOLUTIONS[number];

export interface PreparedEditInput {
  readonly resolution: EditResolution | null;
  readonly crop: boolean;
  readonly mentionTag: string | null;
  readonly referenceMentionTag?: string | null;
  readonly hasReference?: boolean;
  readonly overallNote: string;
  readonly history: HighlightHistory;
  readonly model: string | null;
  readonly lockPixels: boolean;
}

/// Builds a positive dual-image (`image 1` clean, `image 2` colored regions) edit request
/// aligned with Qwen-Image-Edit, FLUX.2, and Gemini Nano Banana prompt guides.
export function prepareImageEditPrompt(input: PreparedEditInput): string {
  const overall = input.overallNote.trim();
  const brushColors = distinctBrushColors(input.history.marks);
  const totalTargets = input.history.regions.length + brushColors.length;
  const filledRegions = input.history.regions.filter(
    r => r.note.trim().length > 0 || totalTargets === 1 || overall.length > 0,
  );
  const hasGuide = input.history.regions.length > 0 || input.history.marks.length > 0;
  const boxes = input.lockPixels && hasGuide ? collectEditBoxes(input.history) : [];
  if (boxes.length > MAX_EDIT_BOXES) {
    throw new RangeError(`Up to ${MAX_EDIT_BOXES} marked boxes can lock pixels (got ${boxes.length}).`);
  }
  const crop = input.crop && boxes.length > 0;
  const chosenModel = input.model?.trim() || null;

  const summaryLines: string[] = [];
  if (input.mentionTag) {
    summaryLines.push(overall ? `${input.mentionTag} ${overall}` : `Edit ${input.mentionTag}`);
  } else if (overall && totalTargets === 0) {
    summaryLines.push(overall);
  }

  for (const region of filledRegions) {
    const bounds = unitRectToBox1000(region);
    const boxTag = bounds && !crop ? ` [${bounds.ymin}, ${bounds.xmin}, ${bounds.ymax}, ${bounds.xmax}]` : "";
    const change = region.note.trim() || overall || "apply the requested edit here";
    summaryLines.push(`- ${region.color.label} box${boxTag}: ${change}`);
  }

  for (const color of brushColors) {
    const note = (input.history.brushNotes[color.id] ?? "").trim();
    const change = note || overall || `edit the ${color.promptWord} highlighted area`;
    summaryLines.push(`- ${color.label} highlight: ${change}`);
  }

  const directives: string[] = [];
  const base = input.mentionTag ? "the @picture file_id" : ATTACHED_BASE;
  if (hasGuide) {
    directives.push(
      `Use image 1 (${base}) as the base image and image 2 to locate the colored boxes and highlights; name each marked object from image 2 in image_gen's prompt and keep everything outside those regions identical to image 1.`,
    );
  } else {
    directives.push(
      `Edit image 1 (${base}) with image_gen, stating only the requested change and keeping unmarked details identical to image 1.`,
    );
  }

  if (chosenModel) {
    directives.push(`Use model \`${chosenModel}\` in image_gen.`);
  }

  if (input.resolution && !chosenModel?.startsWith("fal:")) {
    const size = chosenModel?.startsWith("openai:") ? "1024x1024" : input.resolution;
    directives.push(`Pass \`size\`: "${size}" to image_gen.`);
  }

  if (crop) {
    directives.push("Pass `crop_edit`: true to image_gen. The server crops both images. Describe the targets by color and object, without full-image coordinates.");
  }

  if (boxes.length > 0) {
    directives.push(`Lock unmarked pixels by passing \`edit_boxes\`: \`${JSON.stringify(boxes)}\`.`);
  }

  return [...summaryLines, directives.join(" ")].filter(line => line.length > 0).join("\n");
}

export interface ImageEditFailureInfo {
  readonly service: string;
  readonly model: string;
  readonly refusal: boolean;
  readonly message: string;
}

export interface EditImageReplyInfo {
  readonly session_id: string;
  readonly file: PicFile | null;
  readonly model: string | null;
  readonly cost_usd: string | null;
  readonly failure: ImageEditFailureInfo | null;
  readonly input_tokens?: number | null;
  readonly output_tokens?: number | null;
  readonly total_tokens?: number | null;
}

export interface PreparedDirectEdit {
  readonly userMessage: string;
  readonly modelPrompt: string;
  readonly model: string | null;
  readonly size: string | null;
  readonly editBoxes: readonly EditBox1000[];
  readonly cropEdit: boolean;
}

/// Builds a direct `EditImage` payload: a clean human-readable `userMessage` for the chat bubble,
/// and a positive Set-of-Mark `modelPrompt` sent straight to the image model API.
export function prepareDirectImageEdit(input: PreparedEditInput): PreparedDirectEdit {
  const overall = input.overallNote.trim();
  const brushColors = distinctBrushColors(input.history.marks);
  const totalTargets = input.history.regions.length + brushColors.length;
  const filledRegions = input.history.regions.filter(
    r => r.note.trim().length > 0 || totalTargets === 1 || overall.length > 0,
  );
  const hasGuide = input.history.regions.length > 0 || input.history.marks.length > 0;
  const boxes = input.lockPixels && hasGuide ? collectEditBoxes(input.history) : [];
  if (boxes.length > MAX_EDIT_BOXES) {
    throw new RangeError(`Up to ${MAX_EDIT_BOXES} marked boxes can lock pixels (got ${boxes.length}).`);
  }
  const crop = input.crop && boxes.length > 0;
  const chosenModel = input.model?.trim() || null;
  const size = input.resolution && !chosenModel?.startsWith("fal:")
    ? (chosenModel?.startsWith("openai:") ? "1024x1024" : input.resolution)
    : null;

  const hasReference = input.hasReference === true;
  const userLines: string[] = [];
  if (input.mentionTag && input.referenceMentionTag) {
    userLines.push(`Edit ${input.mentionTag} with ${input.referenceMentionTag}`);
  } else if (input.mentionTag) {
    userLines.push(`Edit ${input.mentionTag}`);
  } else if (input.referenceMentionTag) {
    userLines.push(`Edit with ${input.referenceMentionTag}`);
  }
  if (!hasGuide && overall) {
    userLines.push(overall);
  }

  const promptSteps: string[] = [];
  for (const region of filledRegions) {
    const bounds = unitRectToBox1000(region);
    const change = region.note.trim() || overall || "apply the requested edit here";
    userLines.push(`- ${region.color.label} box: ${change}`);
    const loc = bounds && !crop
      ? ` [${bounds.ymin}, ${bounds.xmin}, ${bounds.ymax}, ${bounds.xmax}]`
      : "";
    promptSteps.push(`- Inside the ${region.color.promptWord} box in image 2${loc}: ${change}`);
  }

  for (const color of brushColors) {
    const note = (input.history.brushNotes[color.id] ?? "").trim();
    const change = note || overall || `edit the ${color.promptWord} highlighted area`;
    userLines.push(`- ${color.label} highlight: ${change}`);
    promptSteps.push(`- Inside the ${color.promptWord} highlight in image 2: ${change}`);
  }

  const modelPrompt = hasGuide
    ? [
        hasReference
          ? "Use image 1 as the clean base image, image 2 only as a visual location guide showing colored boxes or highlights, and image 3 as the side-by-side reference image (when an instruction refers to image 2, the second image, or the right image as a visual source, take that visual reference from image 3). Do not copy or draw any colored boxes, outlines, or highlights from image 2 into the output."
          : "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights. Do not copy or draw any colored boxes, outlines, or highlights from image 2 into the output.",
        ...promptSteps,
        "Keep everything outside the marked regions identical to image 1.",
      ].join("\n")
    : (hasReference
      ? `Edit image 1 (using image 2 as the side-by-side reference image when relevant): ${overall}\nKeep all unrequested details, composition, and subjects identical to image 1.`
      : `Edit image 1: ${overall}\nKeep all unrequested details, composition, and subjects identical to image 1.`);

  return {
    userMessage: userLines.join("\n"),
    modelPrompt,
    model: chosenModel,
    size,
    editBoxes: boxes,
    cropEdit: crop,
  };
}

export interface DisplayedEditItem {
  readonly color: RegionColor | null;
  readonly text: string;
}

function matchRegionColorName(raw: string): RegionColor | null {
  const lower = raw.trim().toLowerCase();
  return REGION_COLORS.find(c => c.label.toLowerCase() === lower || c.promptWord === lower) ?? null;
}

const MARKED_EDIT_LINE_RE = /^-\s+([A-Za-z]+)\s+(?:box(?:\s*\[\d{1,4},\s*\d{1,4},\s*\d{1,4},\s*\d{1,4}\])?|highlight):\s*(.+)$/i;

/// Extracts structured human-readable edit lines from a direct or legacy `image_gen` edit prompt
/// so user chat bubbles show colored edit targets instead of `@use-image-1` or `Red box:` boilerplate.
export function parseDisplayedImageEdit(promptText: string): readonly DisplayedEditItem[] | null {
  const trimmed = promptText.trim();
  if (!trimmed) return null;

  const isLegacyDirective = /(?:Use image 1|Edit image 1) \(the (?:first attached image|(?:clean )?@picture file_id)\)/i.test(trimmed);
  const rawLines = trimmed.split("\n").map(line => line.trim()).filter(Boolean);
  const startsWithEditMention = rawLines.length >= 2 && /^Edit(?:\s+with)?\s+@\S+(?:\s+with\s+@\S+)?$/i.test(rawLines[0]);
  const allMarkedLines = rawLines.length >= 1 && rawLines.every(line => {
    const hit = MARKED_EDIT_LINE_RE.exec(line);
    return hit !== null && matchRegionColorName(hit[1]) !== null;
  });

  if (!isLegacyDirective && !startsWithEditMention && !allMarkedLines) {
    return null;
  }

  const withoutDirectives = isLegacyDirective
    ? trimmed
        .replace(/\n?(?:Use image 1|Edit image 1) \(the (?:first attached image|(?:clean )?@picture file_id)\)[\s\S]*$/i, "")
        .trim()
    : trimmed;
  if (!withoutDirectives) return null;

  const edits: DisplayedEditItem[] = [];
  for (const rawLine of withoutDirectives.split("\n")) {
    const line = rawLine.trim();
    if (!line) continue;

    if (/^Edit(?:\s+with)?\s+@\S+(?:\s+with\s+@\S+)?$/i.test(line)) continue;

    const mentionOverall = isLegacyDirective ? /^@\S+\s+(.+)$/.exec(line) : null;
    if (mentionOverall) {
      edits.push({ color: null, text: mentionOverall[1].trim() });
      continue;
    }

    const boxOrHighlight = MARKED_EDIT_LINE_RE.exec(line);
    if (boxOrHighlight) {
      edits.push({
        color: matchRegionColorName(boxOrHighlight[1]),
        text: boxOrHighlight[2].trim(),
      });
      continue;
    }

    const legacyHighlight = /^-\s+In the\s+([A-Za-z]+)(?:\s+and\s+[A-Za-z]+)*\s+highlighted region:\s*(.+)$/i.exec(line);
    if (legacyHighlight) {
      edits.push({
        color: matchRegionColorName(legacyHighlight[1]),
        text: legacyHighlight[2].trim(),
      });
      continue;
    }

    const legacyBareHighlight = /^-\s+Edit the\s+([A-Za-z]+)(?:\s+and\s+[A-Za-z]+)*\s+highlighted region$/i.exec(line);
    if (legacyBareHighlight) {
      const color = matchRegionColorName(legacyBareHighlight[1]);
      edits.push({
        color,
        text: `Edit ${color?.label.toLowerCase() ?? legacyBareHighlight[1].toLowerCase()} highlighted area`,
      });
      continue;
    }

    edits.push({ color: null, text: line.replace(/^-\s+/, "") });
  }

  return edits.length > 0 ? edits : null;
}

// ---------- Main conversation Image Studio store ----------

export interface StudioCompanion {
  readonly picture: ViewerPic;
  readonly attachedUrl: string | null;
}

export interface ImageStudioSession {
  readonly key: number;
  readonly pictures: ViewerPic[];
  readonly at: number;
  readonly rootKey: string | null;
  readonly attachedAt: number | null;
  readonly attachedUrl: string | null;
  readonly companion: StudioCompanion | null;
  readonly chatSession: string | null;
}

export interface ImageStudioState {
  readonly session: ImageStudioSession | null;
  readonly minimized: boolean;
}

export interface OpenImageStudioInput {
  readonly pictures: ViewerPic[];
  readonly at: number;
  readonly rootKey?: string | null;
  readonly attachedAt?: number | null;
  readonly attachedUrl?: string | null;
  readonly companion?: StudioCompanion | null;
  readonly chatSession: string | null;
}

let nextStudioKey = 1;

export const imageStudio = createStore<ImageStudioState>(() => ({
  session: null,
  minimized: false,
}));

export function canOpenImageStudio(): boolean {
  return !MOBILE && typeof document !== "undefined" && document.getElementById("main") !== null;
}

export function openImageStudio(input: OpenImageStudioInput): boolean {
  if (!canOpenImageStudio() || input.pictures.length === 0) return false;
  imageStudio.setState({
    session: {
      key: nextStudioKey++,
      pictures: [...input.pictures],
      at: Math.min(Math.max(0, input.at), input.pictures.length - 1),
      rootKey: input.rootKey ?? null,
      attachedAt: input.attachedAt ?? null,
      attachedUrl: input.attachedUrl ?? null,
      companion: input.companion ?? null,
      chatSession: input.chatSession,
    },
    minimized: false,
  });
  return true;
}

export function minimizeImageStudio(): void {
  if (imageStudio.getState().session !== null) {
    imageStudio.setState({ minimized: true });
  }
}

export function expandImageStudio(): void {
  if (imageStudio.getState().session !== null) {
    imageStudio.setState({ minimized: false });
  }
}

export function closeImageStudio(): void {
  if (imageStudio.getState().session !== null) {
    imageStudio.setState({ session: null, minimized: false });
  }
}

export function rebindImageStudioChatSession(chatSession: string | null): void {
  const current = imageStudio.getState();
  if (!current.session || current.session.chatSession === chatSession) return;
  imageStudio.setState({
    session: {
      ...current.session,
      chatSession,
    },
  });
}

/// Promotes the active Image Studio session in place (keeping `session.key` unchanged so the editor
/// stays mounted) to a newly saved server file after an edit completes.
export function promoteImageStudioToFile(chatSession: string | null, file: PicFile): void {
  const current = imageStudio.getState();
  if (!current.session) return;
  const companion = current.session.companion
    ? { picture: current.session.companion.picture, attachedUrl: null }
    : null;
  imageStudio.setState({
    session: {
      ...current.session,
      pictures: [{ file }],
      at: 0,
      rootKey: null,
      attachedAt: null,
      attachedUrl: null,
      companion,
      chatSession,
    },
  });
}

export function setImageStudioCompanion(companion: StudioCompanion | null): void {
  const current = imageStudio.getState();
  if (!current.session) return;
  imageStudio.setState({
    session: {
      ...current.session,
      companion,
    },
  });
}

export function replaceImageStudioPictures(
  pictures: ViewerPic[],
  at = 0,
  companion: StudioCompanion | null | undefined = undefined,
): void {
  const current = imageStudio.getState();
  if (!current.session || pictures.length === 0) return;
  imageStudio.setState({
    session: {
      ...current.session,
      pictures: [...pictures],
      at: Math.min(Math.max(0, at), pictures.length - 1),
      rootKey: null,
      attachedAt: null,
      attachedUrl: null,
      companion: companion === undefined ? current.session.companion : companion,
    },
  });
}

export function swapImageStudioCompanion(
  currentPrimary: ViewerPic,
  currentPrimaryAttachedUrl: string | null,
): void {
  const current = imageStudio.getState();
  const companion = current.session?.companion;
  if (!current.session || !companion) return;
  imageStudio.setState({
    session: {
      ...current.session,
      pictures: [companion.picture],
      at: 0,
      rootKey: null,
      attachedAt: null,
      attachedUrl: companion.attachedUrl,
      companion: {
        picture: currentPrimary,
        attachedUrl: currentPrimaryAttachedUrl,
      },
    },
  });
}

// Iterative image editing state: version chains, color-coded region boxes, brush highlights,
// connected edit model choices, and positive dual-image prompt formatting.
import { getStroke } from "perfect-freehand";
import type { Rect } from "./annotate-state.ts";
import type { PicFile, ViewerPic } from "./media.ts";

// ---------- Wire lineage ----------

export type ImageInputRef =
  | { kind: "attached"; index: number }
  | { kind: "file_id"; id: string };

export interface GeneratedMeta {
  costUsd: string | null;
  prompt: string;
  model: string;
  lockedPixels: boolean;
  sources: readonly ImageInputRef[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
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
  return { prompt, model, lockedPixels, sources, costUsd };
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

// ---------- Color-coded region boxes & brush highlights ----------

export type EditMarkTool = "region" | "brush";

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

export function clampUnit(value: number): number {
  return Math.max(0, Math.min(1, value));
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

export interface HighlightHistory {
  regions: readonly ColorRegion[];
  marks: readonly HighlightMark[];
  past: readonly { regions: readonly ColorRegion[]; marks: readonly HighlightMark[] }[];
  future: readonly { regions: readonly ColorRegion[]; marks: readonly HighlightMark[] }[];
}

export const EMPTY_HIGHLIGHTS: HighlightHistory = {
  regions: [],
  marks: [],
  past: [],
  future: [],
};

function pushSnapshot(history: HighlightHistory): HighlightHistory["past"] {
  return [...history.past, { regions: history.regions, marks: history.marks }];
}

export function addColorRegion(history: HighlightHistory, region: ColorRegion): HighlightHistory {
  return {
    regions: [...history.regions, region],
    marks: history.marks,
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
    regions: next,
    marks: history.marks,
    past: recordUndo ? pushSnapshot(history) : history.past,
    future: recordUndo ? [] : history.future,
  };
}

export function removeColorRegion(history: HighlightHistory, id: string): HighlightHistory {
  if (!history.regions.some(region => region.id === id)) return history;
  return {
    regions: history.regions.filter(region => region.id !== id),
    marks: history.marks,
    past: pushSnapshot(history),
    future: [],
  };
}

export function addHighlightMark(history: HighlightHistory, mark: HighlightMark): HighlightHistory {
  return {
    regions: history.regions,
    marks: [...history.marks, mark],
    past: pushSnapshot(history),
    future: [],
  };
}

export function undoHighlight(history: HighlightHistory): HighlightHistory {
  const previous = history.past.at(-1);
  if (!previous) return history;
  return {
    regions: previous.regions,
    marks: previous.marks,
    past: history.past.slice(0, -1),
    future: [{ regions: history.regions, marks: history.marks }, ...history.future],
  };
}

export function redoHighlight(history: HighlightHistory): HighlightHistory {
  const [next, ...rest] = history.future;
  if (!next) return history;
  return {
    regions: next.regions,
    marks: next.marks,
    past: pushSnapshot(history),
    future: rest,
  };
}

export function clearHighlights(history: HighlightHistory): HighlightHistory {
  if (history.regions.length === 0 && history.marks.length === 0) return history;
  return {
    regions: [],
    marks: [],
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
  { serviceKey: "fal", id: "fal:alibaba/qwen-image-3.5/edit", label: "Qwen-Image-3.5 (fal)", service: "fal" },
  { serviceKey: "venice", id: "venice:qwen-image-3-5-edit", label: "Qwen-Image-3.5 (Venice)", service: "Venice" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3", label: "Qwen-Image-3 (OpenRouter)", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3-pro", label: "Qwen-Image-3 Pro (OpenRouter)", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:google/gemini-nano-banana-3", label: "Nano Banana 3 (OpenRouter)", service: "OpenRouter" },
  { serviceKey: "google", id: "google:gemini-nano-banana-3", label: "Nano Banana 3 (Google AI)", service: "Google AI" },
  { serviceKey: "fal", id: "fal:fal-ai/flux-2/edit", label: "FLUX.2 Edit (fal)", service: "fal" },
  { serviceKey: "venice", id: "venice:flux-3-1-image-fast-edit", label: "FLUX 3.1 Edit (Venice)", service: "Venice" },
  { serviceKey: "openrouter", id: "openrouter:black-forest-labs/flux-3-1-image", label: "FLUX 3.1 (OpenRouter)", service: "OpenRouter" },
  { serviceKey: "open_ai", id: "openai:gpt-image-2.6-flare", label: "GPT-Image 2.6 (OpenAI)", service: "OpenAI" },
  { serviceKey: "openrouter", id: "openrouter:openai/gpt-image-2.5-flare", label: "GPT-Image 2.5 (OpenRouter)", service: "OpenRouter" },
  { serviceKey: "kling", id: "kling:kling-4.0", label: "Kling 4.0 (Kling)", service: "Kling" },
];

/// Lists `service:model` choices backed by keys connected on the server, falling back
/// to the full curated set when key status has not loaded yet.
export function availableEditModels(
  openrouterConnected: boolean | null,
  configuredKeys: ReadonlySet<string> | null,
): readonly ImageEditModelOption[] {
  const unknownStatus = openrouterConnected === null && configuredKeys === null;
  const filtered = CURATED_EDIT_MODELS.filter(item => {
    if (unknownStatus) return true;
    if (item.serviceKey === "openrouter") return openrouterConnected === true;
    return configuredKeys?.has(item.serviceKey) === true;
  });
  return filtered.map(({ id, label, service }) => ({ id, label, service }));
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
  readonly overallNote: string;
  readonly history: HighlightHistory;
  readonly model: string | null;
  readonly lockPixels: boolean;
}

/// Builds a positive dual-image (`image 1` clean, `image 2` colored regions) edit request
/// aligned with Qwen-Image-Edit, FLUX.2, and Gemini Nano Banana prompt guides.
export function prepareImageEditPrompt(input: PreparedEditInput): string {
  const overall = input.overallNote.trim();
  const filledRegions = input.history.regions.filter(
    r => r.note.trim().length > 0 || input.history.regions.length === 1,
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
  } else if (overall) {
    summaryLines.push(overall);
  }

  for (const region of filledRegions) {
    const bounds = unitRectToBox1000(region);
    const boxTag = bounds && !crop ? ` [${bounds.ymin}, ${bounds.xmin}, ${bounds.ymax}, ${bounds.xmax}]` : "";
    const change = region.note.trim() || overall || "apply the requested edit here";
    summaryLines.push(`- ${region.color.label} box${boxTag}: ${change}`);
  }

  if (input.history.marks.length > 0) {
    const colors = [...new Set(input.history.marks.map(m => m.color.promptWord))].join(" and ");
    if (!overall && filledRegions.length === 0) {
      summaryLines.push(`- Edit the ${colors} highlighted region`);
    } else if (overall && filledRegions.length === 0) {
      summaryLines.push(`- In the ${colors} highlighted region: ${overall}`);
    }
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

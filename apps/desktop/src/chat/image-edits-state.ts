// Iterative image editing state: version chains, color-coded region boxes, brush highlights,
// connected edit model choices, and positive dual-image prompt formatting.
import { getStroke } from "perfect-freehand";
import { createStore } from "zustand";
import type { ListedMediaModel } from "../settings/models-state.ts";
import { MOBILE } from "../ui/platform.ts";
import type { Rect } from "./annotate-state.ts";
import type { PicFile, ViewerPic } from "./media.ts";
import {
  collectEditPolygons, isLassoRegion, parsePolygon1000, scaleLassoPointsToBox,
  type EditPoint1000, type EditPolygon1000, type LassoPoint,
} from "./image-lasso.ts";
import { mediaServiceKeyForId } from "./model-state.ts";

export { collectEditPolygons, isLassoRegion, type EditPoint1000, type EditPolygon1000, type LassoPoint };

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
  cropEdit: boolean;
  size: EditResolution | null;
  editBoxes: readonly EditBox1000[];
  editPolygons: readonly EditPolygon1000[];
  expandPadding: ExpandPadding1000 | null;
  sources: readonly ImageInputRef[];
  sourceFiles: readonly PicFile[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function optNonNegInt(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value >= 0
    ? Math.round(value)
    : null;
}

function parseBox1000(item: unknown): EditBox1000 | null {
  if (!isRecord(item)) return null;
  const ymin = optNonNegInt(item.ymin);
  const xmin = optNonNegInt(item.xmin);
  const ymax = optNonNegInt(item.ymax);
  const xmax = optNonNegInt(item.xmax);
  if (
    ymin === null || xmin === null || ymax === null || xmax === null
    || ymin >= ymax || xmin >= xmax || ymax > 1000 || xmax > 1000
  ) {
    return null;
  }
  return { ymin, xmin, ymax, xmax };
}

function extractBoxesFromPrompt(prompt: string): EditBox1000[] {
  const out: EditBox1000[] = [];
  const re = /\[\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*\]/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(prompt)) !== null && out.length < MAX_EDIT_BOXES) {
    const parsed = parseBox1000({
      ymin: Number(match[1]),
      xmin: Number(match[2]),
      ymax: Number(match[3]),
      xmax: Number(match[4]),
    });
    if (parsed) out.push(parsed);
  }
  return out;
}

function parseExpandPadding1000(item: unknown): ExpandPadding1000 | null {
  if (!isRecord(item)) return null;
  const top = optNonNegInt(item.top);
  const right = optNonNegInt(item.right);
  const bottom = optNonNegInt(item.bottom);
  const left = optNonNegInt(item.left);
  if (
    top === null || right === null || bottom === null || left === null
    || top > MAX_EXPAND_PADDING || right > MAX_EXPAND_PADDING
    || bottom > MAX_EXPAND_PADDING || left > MAX_EXPAND_PADDING
    || (top === 0 && right === 0 && bottom === 0 && left === 0)
  ) {
    return null;
  }
  return { top, right, bottom, left };
}

function parsePicFile(item: unknown): PicFile | null {
  if (!isRecord(item)) return null;
  const id = typeof item.id === "string" ? item.id.trim() : "";
  if (!id) return null;
  const name = typeof item.name === "string" && item.name.trim() ? item.name.trim() : "Original picture";
  const mime = typeof item.mime === "string" && item.mime.trim() ? item.mime.trim() : "image/png";
  const size = optNonNegInt(item.size);
  return size !== null ? { id, name, mime, size } : { id, name, mime };
}

/// Narrows raw `SentImage.generated` data from Rust at the boundary.
export function parseGeneratedMeta(raw: unknown): GeneratedMeta | null {
  if (!isRecord(raw)) return null;
  const prompt = typeof raw.prompt === "string" ? raw.prompt : "";
  const model = typeof raw.model === "string" ? raw.model : "";
  const lockedPixels = raw.locked_pixels === true;
  const cropEdit = raw.crop_edit === true;
  const size: EditResolution | null = isEditResolution(raw.size) ? raw.size : null;
  const editBoxes: EditBox1000[] = [];
  if (Array.isArray(raw.edit_boxes)) {
    for (const item of raw.edit_boxes) {
      const box = parseBox1000(item);
      if (box && editBoxes.length < MAX_EDIT_BOXES) editBoxes.push(box);
    }
  }
  const expandPadding = parseExpandPadding1000(raw.expand_padding);
  const editPolygons: EditPolygon1000[] = [];
  if (Array.isArray(raw.edit_polygons)) {
    for (const item of raw.edit_polygons) {
      const poly = parsePolygon1000(item);
      if (poly && editPolygons.length < MAX_EDIT_BOXES) editPolygons.push(poly);
    }
  }
  if (editBoxes.length === 0 && editPolygons.length === 0 && lockedPixels && expandPadding === null) {
    editBoxes.push(...extractBoxesFromPrompt(prompt));
  }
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

  const sourceFiles: PicFile[] = [];
  if (Array.isArray(raw.source_files)) {
    for (const item of raw.source_files) {
      const parsed = parsePicFile(item);
      if (parsed) sourceFiles.push(parsed);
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
    cropEdit,
    size,
    editBoxes,
    editPolygons,
    expandPadding,
    sources,
    sourceFiles,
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
      kind: "source";
      file: PicFile;
      turnIndex: number;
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
      cropEdit?: boolean;
      size?: EditResolution | null;
      editBoxes?: readonly EditBox1000[];
      editPolygons?: readonly EditPolygon1000[];
      expandPadding?: ExpandPadding1000 | null;
      sources: readonly ImageInputRef[];
      sourceFiles?: readonly PicFile[];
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
  cropEdit: boolean;
  size: EditResolution | null;
  editBoxes: readonly EditBox1000[];
  editPolygons: readonly EditPolygon1000[];
  expandPadding: ExpandPadding1000 | null;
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
  if (entry.kind === "generated" || entry.kind === "source") return `file:${entry.file.id}`;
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

    if (entry.kind === "user") {
      byKey.set(key, entry);
      orderedKeys.push(key);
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

    if (entry.kind === "source") {
      byKey.set(key, entry);
      orderedKeys.push(key);
      parentOf.set(key, null);
      continue;
    }

    // Seed any unattached `read_file` source picture referenced by `file_id` before `key`
    // so agent-edited photos reconstruct their `Original -> v1` lineage cleanly.
    for (const ref of entry.sources) {
      if (ref.kind !== "file_id") continue;
      const candidate = `file:${ref.id}`;
      if (candidate === key || byKey.has(candidate)) continue;
      const matched = entry.sourceFiles?.find(item => item.id === ref.id) ?? null;
      const sourceFile: PicFile = matched ?? {
        id: ref.id,
        name: "Original picture",
        mime: entry.file.mime || "image/png",
      };
      byKey.set(candidate, {
        kind: "source",
        file: sourceFile,
        turnIndex: entry.turnIndex,
      });
      orderedKeys.push(candidate);
      parentOf.set(candidate, null);
    }

    byKey.set(key, entry);
    orderedKeys.push(key);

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
    const startsFromOriginal = rootEntry?.kind === "user" || rootEntry?.kind === "source";

    const iterations: ImageIteration[] = keys.flatMap((key, step): ImageIteration[] => {
      const entry = byKey.get(key);
      if (!entry) return [];
      const parentKey = parentOf.get(key) ?? null;
      const badge = startsFromOriginal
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
          cropEdit: false,
          size: null,
          editBoxes: [],
          editPolygons: [],
          expandPadding: null,
          parentKey,
          fileId: entry.fileId,
          viewerPic,
        }];
      }

      if (entry.kind === "source") {
        return [{
          key,
          step,
          badge,
          name: entry.file.name || "Original picture",
          prompt: "",
          costUsd: null,
          inputTokens: null,
          outputTokens: null,
          totalTokens: null,
          model: null,
          lockedPixels: false,
          cropEdit: false,
          size: null,
          editBoxes: [],
          editPolygons: [],
          expandPadding: null,
          parentKey,
          fileId: entry.file.id,
          viewerPic: { file: entry.file },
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
        cropEdit: entry.cropEdit ?? false,
        size: entry.size ?? null,
        editBoxes: entry.editBoxes ?? [],
        editPolygons: entry.editPolygons ?? [],
        expandPadding: entry.expandPadding ?? null,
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

export const MAX_COMPARE_MODELS = 3;

/// Toggles `modelId` in an ordered compare list capped at `MAX_COMPARE_MODELS` (3).
export function toggleCompareModel(
  current: readonly string[],
  modelId: string,
): readonly string[] {
  const trimmed = modelId.trim();
  if (!trimmed) return current;
  if (current.includes(trimmed)) {
    return current.filter(id => id !== trimmed);
  }
  if (current.length >= MAX_COMPARE_MODELS) {
    return current;
  }
  return [...current, trimmed];
}

/// Up to `MAX_COMPARE_MODELS` sibling versions sharing `active.parentKey` (including `active`).
export function siblingIterationsFor(
  group: IterationGroup | null,
  active: ImageIteration | null,
): readonly ImageIteration[] {
  if (!group || !active || active.parentKey === null) return [];
  const siblings = group.iterations.filter(item => item.parentKey === active.parentKey);
  if (siblings.length < 2) return [];
  if (siblings.length <= MAX_COMPARE_MODELS) return siblings;
  const activeIndex = siblings.findIndex(item => item.key === active.key);
  const anchor = activeIndex >= 0 ? activeIndex : siblings.length - 1;
  const start = Math.max(0, Math.min(siblings.length - MAX_COMPARE_MODELS, anchor - 1));
  return siblings.slice(start, start + MAX_COMPARE_MODELS);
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

const QUICK_ACTION_PROMPT_LABELS: readonly (readonly [string, string])[] = [
  [
    "remove the marked object completely and reconstruct the background to match surrounding textures, perspective, and lighting",
    "Remove marked object",
  ],
  [
    "sharpen and restore crisp natural details, clean edges, and realistic surface texture inside this area",
    "Fix detail",
  ],
  [
    "isolate the main foreground subject and replace the background with a clean solid neutral studio backdrop while keeping exact subject edges, hair, and lighting",
    "Remove background",
  ],
  [
    "increase clarity, fine surface texture, natural lighting balance, and crisp high-resolution detail while keeping the exact composition, colors, and subjects unchanged",
    "Enhance detail",
  ],
  [
    "extend the scene naturally to fill the expanded canvas.",
    "Expand canvas",
  ],
];

function compactInstructionPhrase(raw: string): string {
  const trimmed = raw.trim();
  const lower = trimmed.toLowerCase();
  for (const [needle, label] of QUICK_ACTION_PROMPT_LABELS) {
    if (lower === needle) return label;
  }
  return trimmed;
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
    const wholeMatch = /^(?:Edit image 1|Extend image 1 outward into the expanded margins(?:\s*\([^)]*\))?):\s*(.+)$/i.exec(line);
    if (wholeMatch) {
      extracted.push(compactInstructionPhrase(wholeMatch[1]));
      continue;
    }
    const insideMatch = /^-\s*Inside the\s+([a-z]+)\s+(?:box|lasso|highlight)\s+in image 2(?:\s*\[[^\]]*\])?:\s*(.+)$/i.exec(line);
    if (insideMatch) {
      const colorWord = insideMatch[1];
      const color = REGION_COLORS.find(c => c.promptWord.toLowerCase() === colorWord.toLowerCase());
      const prefix = color ? `${color.label}: ` : "";
      extracted.push(`${prefix}${compactInstructionPhrase(insideMatch[2])}`);
      continue;
    }
    const userBoxMatch = /^-\s*([A-Za-z]+)\s+(?:box|lasso|highlight):\s*(.+)$/i.exec(line);
    if (userBoxMatch) {
      extracted.push(`${userBoxMatch[1]}: ${compactInstructionPhrase(userBoxMatch[2])}`);
      continue;
    }
    extracted.push(compactInstructionPhrase(line));
  }

  if (extracted.length === 0) {
    const fallback = lines[0].replace(/^Use image 1[^.;]*[.;]\s*/i, "").trim() || lines[0];
    return compactInstructionPhrase(fallback);
  }
  if (extracted.length === 1) {
    return extracted[0].replace(/^[A-Za-z]+:\s*/, "") || extracted[0];
  }
  return extracted.join(" · ");
}

// ---------- Color-coded region boxes & brush highlights ----------

export type EditMarkTool = "region" | "lasso" | "brush" | "eraser";

export type EditScope = "full" | "lock" | "crop" | "expand";

export const MAX_EXPAND_PADDING = 2000;

export const DEFAULT_EXPAND_PROMPT = "Extend the scene naturally to fill the expanded canvas.";

export interface ExpandPadding1000 {
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly left: number;
}

export type ExpandPreset = "16:9" | "5:4" | "1:1" | "4:5" | "9:16" | "+25%";

export const EXPAND_PRESETS: readonly ExpandPreset[] = [
  "16:9",
  "5:4",
  "1:1",
  "4:5",
  "9:16",
  "+25%",
];

const EXPAND_PRESET_RATIOS: Record<Exclude<ExpandPreset, "+25%">, number> = {
  "16:9": 16 / 9,
  "5:4": 5 / 4,
  "1:1": 1,
  "4:5": 4 / 5,
  "9:16": 9 / 16,
};

export function hasExpandPadding(padding: ExpandPadding1000 | null): padding is ExpandPadding1000 {
  return padding !== null
    && (padding.top > 0 || padding.right > 0 || padding.bottom > 0 || padding.left > 0);
}

/// Computes normalized `0..=2000` expansion margins for an aspect-ratio or `+25%` preset
/// relative to `baseSize`; if `baseSize` already matches the ratio, expands symmetrically by +20%.
export function computeExpandPaddingForPreset(
  preset: ExpandPreset,
  baseSize: { width: number; height: number } | null,
): ExpandPadding1000 {
  if (preset === "+25%") {
    return { top: 125, right: 125, bottom: 125, left: 125 };
  }

  const w = baseSize && baseSize.width > 0 ? baseSize.width : 1000;
  const h = baseSize && baseSize.height > 0 ? baseSize.height : 1000;
  const targetRatio = EXPAND_PRESET_RATIOS[preset];
  const curRatio = w / h;
  const clampPad = (val: number) => Math.max(0, Math.min(MAX_EXPAND_PADDING, Math.round(val)));

  if (Math.abs(curRatio - targetRatio) / targetRatio <= 0.015) {
    return { top: 100, right: 100, bottom: 100, left: 100 };
  }

  if (curRatio < targetRatio) {
    const targetW = h * targetRatio;
    const each = clampPad(((targetW - w) / w) * 500);
    return { top: 0, right: each, bottom: 0, left: each };
  }

  const targetH = w / targetRatio;
  const each = clampPad(((targetH - h) / h) * 500);
  return { top: each, right: 0, bottom: each, left: 0 };
}

export function matchingExpandPreset(
  padding: ExpandPadding1000,
  baseSize: { width: number; height: number } | null,
): ExpandPreset | null {
  for (const preset of EXPAND_PRESETS) {
    const candidate = computeExpandPaddingForPreset(preset, baseSize);
    if (
      Math.abs(candidate.top - padding.top) <= 2
      && Math.abs(candidate.right - padding.right) <= 2
      && Math.abs(candidate.bottom - padding.bottom) <= 2
      && Math.abs(candidate.left - padding.left) <= 2
    ) {
      return preset;
    }
  }

  return null;
}

export interface ExpandedDimensions {
  readonly baseWidth: number;
  readonly baseHeight: number;
  readonly padTop: number;
  readonly padRight: number;
  readonly padBottom: number;
  readonly padLeft: number;
  readonly outWidth: number;
  readonly outHeight: number;
}

export function computeExpandedDimensions(
  baseWidthRaw: number,
  baseHeightRaw: number,
  padding: ExpandPadding1000,
): ExpandedDimensions {
  const baseWidth = Math.max(1, Math.round(baseWidthRaw));
  const baseHeight = Math.max(1, Math.round(baseHeightRaw));
  const sidePx = (side: number, permille: number) => (
    permille <= 0 ? 0 : Math.max(1, Math.round((side * permille) / 1000))
  );
  const padTop = sidePx(baseHeight, padding.top);
  const padRight = sidePx(baseWidth, padding.right);
  const padBottom = sidePx(baseHeight, padding.bottom);
  const padLeft = sidePx(baseWidth, padding.left);
  return {
    baseWidth,
    baseHeight,
    padTop,
    padRight,
    padBottom,
    padLeft,
    outWidth: baseWidth + padLeft + padRight,
    outHeight: baseHeight + padTop + padBottom,
  };
}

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
  readonly points?: readonly (readonly [number, number])[] | null;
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
    points: null,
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
  patch: Partial<Pick<ColorRegion, "left" | "top" | "width" | "height" | "note" | "color" | "points">>,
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

export function collectEditBoxes(history: HighlightHistory, includeLassos = false): EditBox1000[] {
  const out: EditBox1000[] = [];

  for (const region of history.regions) {
    if (!includeLassos && isLassoRegion(region)) continue;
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
  readonly maxImages: number;
  readonly maxInputPixels: number | null;
  readonly minInputEdge: number | null;
  readonly inputDivisor: number | null;
  readonly resolutions: readonly EditResolution[];
  readonly aspectRatios: readonly string[];
  readonly cropTiers: readonly number[];
}

export const CUSTOM_MODEL_PICK = "__custom__";

const DEFAULT_MAX_INPUT_PIXELS = 16_777_216;
const MAX_STAGE_SIDE = 8192;

export function isEditResolution(value: unknown): value is EditResolution {
  return value === "512"
    || value === "1K"
    || value === "2K"
    || value === "4K"
    || value === "1024x1024";
}

function normalizeListedResolutions(raw: readonly string[]): EditResolution[] {
  const mapped = new Set<EditResolution>();
  for (const item of raw) {
    const trimmed = item.trim();
    if (trimmed === "512" || trimmed === "0.5K" || trimmed === "0.5k" || trimmed === "512px") {
      mapped.add("512");
    } else if (trimmed === "1K" || trimmed === "1k") {
      mapped.add("1K");
    } else if (trimmed === "2K" || trimmed === "2k") {
      mapped.add("2K");
    } else if (trimmed === "4K" || trimmed === "4k") {
      mapped.add("4K");
    } else if (trimmed === "1024x1024" || trimmed === "1024X1024") {
      mapped.add("1024x1024");
    }
  }
  const ordered: EditResolution[] = [];
  for (const tier of ["512", "1K", "2K", "4K", "1024x1024"] as const) {
    if (mapped.has(tier)) ordered.push(tier);
  }
  return ordered;
}

export function fallbackEditModelSpec(
  id: string,
  label?: string,
  service?: string,
): ImageEditModelOption {
  const lower = id.trim().toLowerCase();
  const resolvedLabel = label ?? shortModelLabel(id) ?? id;
  const resolvedService = service ?? (
    lower.startsWith("openrouter:") ? "OpenRouter"
      : lower.startsWith("venice:") ? "Venice"
        : lower.startsWith("google:") ? "Google AI"
          : lower.startsWith("openai:") ? "OpenAI"
            : lower.startsWith("fal:") ? "fal"
              : lower.startsWith("kling:") ? "Kling"
                : "Auto"
  );

  if (lower.startsWith("openai:") && lower.includes("dall-e-2")) {
    return {
      id,
      label: resolvedLabel,
      service: resolvedService,
      maxImages: 1,
      maxInputPixels: 1_048_576,
      minInputEdge: null,
      inputDivisor: null,
      resolutions: ["1024x1024"],
      aspectRatios: ["1:1"],
      cropTiers: [256, 512, 1024],
    };
  }
  if (lower.startsWith("openai:")) {
    return {
      id,
      label: resolvedLabel,
      service: resolvedService,
      maxImages: 4,
      maxInputPixels: DEFAULT_MAX_INPUT_PIXELS,
      minInputEdge: null,
      inputDivisor: null,
      resolutions: ["1024x1024"],
      aspectRatios: ["auto", "1:1", "3:2", "2:3"],
      cropTiers: [1024],
    };
  }
  if (lower.startsWith("fal:")) {
    const twoK = lower.includes("qwen-image") || lower.includes("flux-2");
    return {
      id,
      label: resolvedLabel,
      service: resolvedService,
      maxImages: 4,
      maxInputPixels: DEFAULT_MAX_INPUT_PIXELS,
      minInputEdge: null,
      inputDivisor: null,
      resolutions: [],
      aspectRatios: ["auto"],
      cropTiers: twoK ? [1024, 2048] : [512, 1024, 2048, 4096],
    };
  }
  const cropTiers = lower.startsWith("openrouter:openai/gpt-image-")
    || lower.includes("gemini-3.1-flash-lite")
    || lower.includes("gemini-2.5-flash")
    ? [1024]
    : (lower.includes("gemini-3.1-flash-image")
      ? [512, 1024, 2048, 4096]
      : (lower.includes("qwen-image") || lower.includes("flux-2") || lower.includes("flux.2") || lower.includes("grok-imagine")
        ? [1024, 2048]
        : [1024, 2048, 4096]));
  return {
    id,
    label: resolvedLabel,
    service: resolvedService,
    maxImages: lower.includes("flux-3") ? 10 : 4,
    maxInputPixels: DEFAULT_MAX_INPUT_PIXELS,
    minInputEdge: lower.includes("flux-3") ? 256 : null,
    inputDivisor: null,
    resolutions: ["1K", "2K", "4K"],
    aspectRatios: ["auto"],
    cropTiers,
  };
}

export function resolveEditModelOption(
  models: readonly ImageEditModelOption[],
  modelId: string | null,
): ImageEditModelOption {
  if (modelId) {
    const found = models.find(item => item.id === modelId);
    if (found) return found;
    return fallbackEditModelSpec(modelId);
  }
  return models[0] ?? fallbackEditModelSpec("openrouter:google/gemini-nano-banana-3", "Auto", "Auto");
}

const CURATED_EDIT_MODELS: readonly {
  serviceKey: "fal" | "venice" | "openrouter" | "google" | "open_ai" | "kling" | "grok";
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
  { serviceKey: "grok", id: "grok:grok-imagine-image-2.0", label: "Grok Imagine 2.0", service: "Grok plan" },
];

function listedEntryToEditOption(
  editId: string,
  entry: ListedMediaModel,
): ImageEditModelOption {
  const fallback = fallbackEditModelSpec(editId, entry.label, entry.service);
  const resolutions = Array.isArray(entry.resolutions)
    ? normalizeListedResolutions(entry.resolutions)
    : fallback.resolutions;
  const cropTiers = Array.isArray(entry.crop_tiers) && entry.crop_tiers.length > 0
    ? [...entry.crop_tiers].filter(n => Number.isFinite(n) && n > 0).sort((a, b) => a - b)
    : fallback.cropTiers;
  const aspectRatios = Array.isArray(entry.aspect_ratios) && entry.aspect_ratios.length > 0
    ? [...entry.aspect_ratios]
    : fallback.aspectRatios;
  return {
    id: editId,
    label: entry.label,
    service: entry.service,
    maxImages: typeof entry.max_images === "number" && entry.max_images > 0
      ? entry.max_images
      : fallback.maxImages,
    maxInputPixels: typeof entry.max_input_pixels === "number" && entry.max_input_pixels > 0
      ? entry.max_input_pixels
      : fallback.maxInputPixels,
    minInputEdge: typeof entry.min_input_edge === "number" && entry.min_input_edge > 0
      ? entry.min_input_edge
      : fallback.minInputEdge,
    inputDivisor: typeof entry.input_divisor === "number" && entry.input_divisor > 1
      ? entry.input_divisor
      : fallback.inputDivisor,
    resolutions,
    aspectRatios,
    cropTiers: cropTiers.length > 0 ? cropTiers : fallback.cropTiers,
  };
}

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
        option: listedEntryToEditOption(editId, entry),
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
    .map(({ id, label, service }) => fallbackEditModelSpec(id, label, service));

  return [...live, ...fallbacks];
}

// ---------- Per-model live input frame & selection box limiting ----------

export interface CropBoxLimit {
  readonly maxTilePixelsSide: number;
  readonly maxSpanU: number;
  readonly maxSpanV: number;
}

export interface ModelInputFrame {
  readonly kind: "crop" | "expand" | "padded" | "scaled" | "native";
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
  readonly inputWidth: number;
  readonly inputHeight: number;
  readonly outputWidth: number;
  readonly outputHeight: number;
  readonly badge: string;
  readonly detail: string;
}

export interface ModelCanvasConstraint {
  readonly model: ImageEditModelOption;
  readonly baseWidth: number;
  readonly baseHeight: number;
  readonly scope: EditScope;
  readonly cropLimit: CropBoxLimit | null;
  readonly frame: ModelInputFrame;
  readonly expandPadding: ExpandPadding1000 | null;
  readonly onExpandPaddingChange: ((next: ExpandPadding1000) => void) | null;
}

function maxModelCropSide(model: ImageEditModelOption): number {
  const maxFromTiers = model.cropTiers.length > 0
    ? Math.max(...model.cropTiers)
    : 4096;
  const maxFromPixels = model.maxInputPixels !== null && model.maxInputPixels > 0
    ? Math.floor(Math.sqrt(model.maxInputPixels))
    : 4096;
  return Math.max(64, Math.min(4096, maxFromTiers, maxFromPixels));
}

export function computeCropBoxLimit(
  model: ImageEditModelOption,
  baseWidth: number,
  baseHeight: number,
  scope: EditScope,
): CropBoxLimit | null {
  if (scope !== "crop" || baseWidth <= 0 || baseHeight <= 0) return null;
  const maxTilePixelsSide = maxModelCropSide(model);
  return {
    maxTilePixelsSide,
    maxSpanU: Math.min(1, maxTilePixelsSide / baseWidth),
    maxSpanV: Math.min(1, maxTilePixelsSide / baseHeight),
  };
}

function unionUnitBounds(
  boxes: readonly { left: number; top: number; width: number; height: number }[],
): { minU: number; minV: number; maxU: number; maxV: number } | null {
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

/// Clamps a newly dragged `[start, end]` box so its span (and union with `otherBoxes` in Crop mode)
/// stays inside the selected model's maximum supported square tile.
export function clampNewUnitBox(
  start: readonly [number, number],
  end: readonly [number, number],
  limit: CropBoxLimit | null,
  otherBoxes: readonly { left: number; top: number; width: number; height: number }[] = [],
): { left: number; top: number; width: number; height: number } {
  if (!limit) return normalizeUnitBox(start, end);
  const su = clampUnit(start[0]);
  const sv = clampUnit(start[1]);
  let minAllowedU = Math.max(0, su - limit.maxSpanU);
  let maxAllowedU = Math.min(1, su + limit.maxSpanU);
  let minAllowedV = Math.max(0, sv - limit.maxSpanV);
  let maxAllowedV = Math.min(1, sv + limit.maxSpanV);

  const others = unionUnitBounds(otherBoxes);
  if (others) {
    const unionMinU = Math.max(0, others.maxU - limit.maxSpanU);
    const unionMaxU = Math.min(1, others.minU + limit.maxSpanU);
    if (unionMinU <= unionMaxU) {
      minAllowedU = Math.max(minAllowedU, unionMinU);
      maxAllowedU = Math.min(maxAllowedU, unionMaxU);
    }
    const unionMinV = Math.max(0, others.maxV - limit.maxSpanV);
    const unionMaxV = Math.min(1, others.minV + limit.maxSpanV);
    if (unionMinV <= unionMaxV) {
      minAllowedV = Math.max(minAllowedV, unionMinV);
      maxAllowedV = Math.min(maxAllowedV, unionMaxV);
    }
  }

  const clampedStartU = Math.max(minAllowedU, Math.min(maxAllowedU, su));
  const clampedStartV = Math.max(minAllowedV, Math.min(maxAllowedV, sv));
  const clampedEndU = Math.max(minAllowedU, Math.min(maxAllowedU, clampUnit(end[0])));
  const clampedEndV = Math.max(minAllowedV, Math.min(maxAllowedV, clampUnit(end[1])));
  return normalizeUnitBox([clampedStartU, clampedStartV], [clampedEndU, clampedEndV]);
}

/// Clamps a single-click point box to the selected model's maximum supported square tile.
export function createClampedPointRegion(
  id: string,
  u: number,
  v: number,
  color: RegionColor,
  limit: CropBoxLimit | null,
  otherBoxes: readonly { left: number; top: number; width: number; height: number }[] = [],
  span = DEFAULT_POINT_SPAN,
): ColorRegion {
  if (!limit) return createPointRegion(id, u, v, color, span);
  const w = Math.min(Math.max(0.05, Math.min(0.5, span)), limit.maxSpanU);
  const h = Math.min(Math.max(0.05, Math.min(0.5, span)), limit.maxSpanV);
  let minLeft = 0;
  let maxLeft = Math.max(0, 1 - w);
  let minTop = 0;
  let maxTop = Math.max(0, 1 - h);
  const others = unionUnitBounds(otherBoxes);
  if (others) {
    const uMin = Math.max(0, others.maxU - limit.maxSpanU);
    const uMax = Math.min(maxLeft, others.minU + limit.maxSpanU - w);
    if (uMin <= uMax) {
      minLeft = uMin;
      maxLeft = uMax;
    }
    const vMin = Math.max(0, others.maxV - limit.maxSpanV);
    const vMax = Math.min(maxTop, others.minV + limit.maxSpanV - h);
    if (vMin <= vMax) {
      minTop = vMin;
      maxTop = vMax;
    }
  }
  const left = clampUnit(Math.min(maxLeft, Math.max(minLeft, u - w / 2)));
  const top = clampUnit(Math.min(maxTop, Math.max(minTop, v - h / 2)));
  return { id, color, left, top, width: w, height: h, note: "", points: null };
}

/// Clamps an 8-way box resize handle drag to the selected model's maximum supported square tile.
export function clampResizedUnitBox(
  orig: { left: number; top: number; width: number; height: number },
  dir: ResizeDir,
  u: number,
  v: number,
  minSpan: number,
  limit: CropBoxLimit | null,
  otherBoxes: readonly { left: number; top: number; width: number; height: number }[] = [],
): { left: number; top: number; width: number; height: number } {
  const effectiveMinU = limit ? Math.min(minSpan, limit.maxSpanU) : minSpan;
  const effectiveMinV = limit ? Math.min(minSpan, limit.maxSpanV) : minSpan;
  const raw = resizeUnitBox(orig, dir, u, v, Math.min(effectiveMinU, effectiveMinV));
  if (!limit) return raw;

  const origRight = orig.left + orig.width;
  const origBottom = orig.top + orig.height;
  let { left, top, width, height } = raw;

  if (width > limit.maxSpanU) {
    width = limit.maxSpanU;
    left = dir.includes("w") ? clampUnit(origRight - width) : orig.left;
  }
  if (height > limit.maxSpanV) {
    height = limit.maxSpanV;
    top = dir.includes("n") ? clampUnit(origBottom - height) : orig.top;
  }

  const others = unionUnitBounds(otherBoxes);
  if (others) {
    const minLeft = Math.max(0, others.maxU - limit.maxSpanU);
    const maxRight = Math.min(1, others.minU + limit.maxSpanU);
    if (minLeft < maxRight) {
      if (left < minLeft) {
        const right = left + width;
        left = minLeft;
        width = Math.max(effectiveMinU, right - left);
      }
      if (left + width > maxRight) {
        width = Math.max(effectiveMinU, maxRight - left);
      }
    }
    const minTop = Math.max(0, others.maxV - limit.maxSpanV);
    const maxBottom = Math.min(1, others.minV + limit.maxSpanV);
    if (minTop < maxBottom) {
      if (top < minTop) {
        const bottom = top + height;
        top = minTop;
        height = Math.max(effectiveMinV, bottom - top);
      }
      if (top + height > maxBottom) {
        height = Math.max(effectiveMinV, maxBottom - top);
      }
    }
  }

  return { left, top, width, height };
}

export function clampMovedUnitPosition(
  nextLeft: number,
  nextTop: number,
  width: number,
  height: number,
  limit: CropBoxLimit | null,
  otherBoxes: readonly { left: number; top: number; width: number; height: number }[] = [],
): { left: number; top: number } {
  let minLeft = 0;
  let maxLeft = Math.max(0, 1 - width);
  let minTop = 0;
  let maxTop = Math.max(0, 1 - height);
  const others = limit ? unionUnitBounds(otherBoxes) : null;
  if (limit && others) {
    const uMin = Math.max(0, others.maxU - limit.maxSpanU);
    const uMax = Math.min(maxLeft, others.minU + limit.maxSpanU - width);
    if (uMin <= uMax) {
      minLeft = uMin;
      maxLeft = uMax;
    }
    const vMin = Math.max(0, others.maxV - limit.maxSpanV);
    const vMax = Math.min(maxTop, others.minV + limit.maxSpanV - height);
    if (vMin <= vMax) {
      minTop = vMin;
      maxTop = vMax;
    }
  }
  return {
    left: clampUnit(Math.min(maxLeft, Math.max(minLeft, nextLeft))),
    top: clampUnit(Math.min(maxTop, Math.max(minTop, nextTop))),
  };
}

/// Shrinks/clamps existing region boxes around their union midpoint whenever the user switches
/// into `Crop` mode or picks a model with a smaller maximum crop tile side.
export function clampHistoryToCropLimit(
  history: HighlightHistory,
  limit: CropBoxLimit | null,
): HighlightHistory {
  if (!limit || (history.regions.length === 0 && !history.marks.some(m => m.kind === "box"))) {
    return history;
  }
  const allBoxes: { left: number; top: number; width: number; height: number }[] = [
    ...history.regions,
    ...history.marks.flatMap(m => m.kind === "box" ? [m] : []),
  ];
  const bounds = unionUnitBounds(allBoxes);
  if (!bounds) return history;

  const unionW = bounds.maxU - bounds.minU;
  const unionH = bounds.maxV - bounds.minV;
  if (unionW <= limit.maxSpanU + 1e-6 && unionH <= limit.maxSpanV + 1e-6) {
    return history;
  }

  const scaleU = unionW > limit.maxSpanU ? limit.maxSpanU / unionW : 1;
  const scaleV = unionH > limit.maxSpanV ? limit.maxSpanV / unionH : 1;
  const centerU = (bounds.minU + bounds.maxU) / 2;
  const centerV = (bounds.minV + bounds.maxV) / 2;
  const minW = Math.min(0.04, limit.maxSpanU);
  const minH = Math.min(0.04, limit.maxSpanV);

  const transformBox = <T extends { left: number; top: number; width: number; height: number; points?: readonly (readonly [number, number])[] | null }>(box: T): T => {
    const newW = Math.min(limit.maxSpanU, Math.max(minW, box.width * scaleU));
    const newH = Math.min(limit.maxSpanV, Math.max(minH, box.height * scaleV));
    const boxCenterU = centerU + ((box.left + box.width / 2) - centerU) * scaleU;
    const boxCenterV = centerV + ((box.top + box.height / 2) - centerV) * scaleV;
    const left = clampUnit(Math.min(1 - newW, Math.max(0, boxCenterU - newW / 2)));
    const top = clampUnit(Math.min(1 - newH, Math.max(0, boxCenterV - newH / 2)));
    const nextBox = { left, top, width: newW, height: newH };
    const points = isLassoRegion(box) ? scaleLassoPointsToBox(box.points, box, nextBox) : box.points;
    return { ...box, ...nextBox, ...(points !== undefined ? { points } : {}) };
  };

  return {
    ...history,
    regions: history.regions.map(transformBox),
    marks: history.marks.map(m => m.kind === "box" ? transformBox(m) : m),
    past: pushSnapshot(history),
    future: [],
  };
}

function parseAspectPair(raw: string): readonly [number, number] | null {
  const idx = raw.indexOf(":");
  if (idx <= 0) return null;
  const rw = Number(raw.slice(0, idx).trim());
  const rh = Number(raw.slice(idx + 1).trim());
  if (!Number.isInteger(rw) || !Number.isInteger(rh) || rw <= 0 || rh <= 0 || rw > 100 || rh > 100) {
    return null;
  }
  return [rw, rh];
}

export interface AdaptedImageGeometry {
  readonly contentWidth: number;
  readonly contentHeight: number;
  readonly canvasWidth: number;
  readonly canvasHeight: number;
  readonly padX: number;
  readonly padY: number;
  readonly matchedAspect: string | null;
}

/// Mirrors server `crop::compute_adapted_geometry` so the canvas preview shows exact adapted pixels.
export function computeAdaptedImageGeometry(
  widthRaw: number,
  heightRaw: number,
  model: ImageEditModelOption,
): AdaptedImageGeometry {
  const width = Math.max(1, Math.round(widthRaw));
  const height = Math.max(1, Math.round(heightRaw));
  const maxPx = Math.max(
    1,
    Math.min(DEFAULT_MAX_INPUT_PIXELS, model.maxInputPixels ?? DEFAULT_MAX_INPUT_PIXELS),
  );

  let scale = 1;
  if (model.minInputEdge !== null && model.minInputEdge > 1) {
    const minDim = Math.min(width, height);
    if (minDim < model.minInputEdge) {
      scale = model.minInputEdge / minDim;
    }
  }
  const scaledArea = (width * scale) * (height * scale);
  if (scaledArea > maxPx) {
    scale *= Math.sqrt(maxPx / scaledArea);
  }
  const scaledSide = Math.max(width, height) * scale;
  if (scaledSide > MAX_STAGE_SIDE) {
    scale *= MAX_STAGE_SIDE / scaledSide;
  }

  let contentW = Math.max(1, Math.min(MAX_STAGE_SIDE, Math.round(width * scale)));
  let contentH = Math.max(1, Math.min(MAX_STAGE_SIDE, Math.round(height * scale)));
  while (contentW * contentH > maxPx) {
    if (contentW >= contentH && contentW > 1) contentW -= 1;
    else if (contentH > 1) contentH -= 1;
    else break;
  }

  const allowsAuto = model.aspectRatios.length === 0
    || model.aspectRatios.some(r => r.toLowerCase() === "auto");
  const parsedRatios: { label: string; rw: number; rh: number }[] = [];
  if (!allowsAuto) {
    for (const raw of model.aspectRatios) {
      const pair = parseAspectPair(raw);
      if (pair) parsedRatios.push({ label: raw, rw: pair[0], rh: pair[1] });
    }
  }

  let canvasW = contentW;
  let canvasH = contentH;
  let matchedAspect: string | null = null;

  if (parsedRatios.length > 0) {
    const cur = contentW / contentH;
    let nearLabel: string | null = null;
    let nearRel = Infinity;
    for (const item of parsedRatios) {
      const target = item.rw / item.rh;
      const rel = Math.abs((cur - target) / target);
      if (rel <= 0.02 && rel < nearRel) {
        nearRel = rel;
        nearLabel = item.label;
      }
    }

    if (nearLabel !== null) {
      matchedAspect = nearLabel;
    } else {
      let bestLabel = parsedRatios[0].label;
      let bestW = contentW;
      let bestH = contentH;
      let bestArea = Infinity;

      for (const item of parsedRatios) {
        const target = item.rw / item.rh;
        const cw = cur >= target ? contentW : Math.max(contentW, Math.round(contentH * target));
        const ch = cur >= target ? Math.max(contentH, Math.round(contentW / target)) : contentH;
        const area = cw * ch;
        if (area < bestArea) {
          bestArea = area;
          bestLabel = item.label;
          bestW = cw;
          bestH = ch;
        }
      }

      const paddedArea = bestW * bestH;
      const maxDim = Math.max(bestW, bestH);
      if (paddedArea > maxPx || maxDim > MAX_STAGE_SIDE) {
        const shrink = Math.min(1, Math.sqrt(maxPx / paddedArea), MAX_STAGE_SIDE / maxDim);
        contentW = Math.max(1, Math.floor(contentW * shrink));
        contentH = Math.max(1, Math.floor(contentH * shrink));
        bestW = Math.max(contentW, Math.floor(bestW * shrink));
        bestH = Math.max(contentH, Math.floor(bestH * shrink));
        while (bestW * bestH > maxPx) {
          if (bestW >= bestH && bestW > 1) {
            bestW -= 1;
            contentW = Math.min(contentW, bestW);
          } else if (bestH > 1) {
            bestH -= 1;
            contentH = Math.min(contentH, bestH);
          } else {
            break;
          }
        }
      }
      canvasW = bestW;
      canvasH = bestH;
      matchedAspect = bestLabel;
    }
  }

  const div = model.inputDivisor;
  if (div !== null && div > 1) {
    const align = (v: number) => (v < div ? div : Math.floor(v / div) * div);
    if (canvasW === contentW && canvasH === contentH) {
      let aw = align(contentW);
      let ah = align(contentH);
      if (model.minInputEdge !== null) {
        while (Math.min(aw, ah) < model.minInputEdge && (aw + div) * (ah + div) <= maxPx) {
          if (aw < model.minInputEdge) aw += div;
          if (ah < model.minInputEdge) ah += div;
        }
      }
      contentW = aw;
      contentH = ah;
      canvasW = aw;
      canvasH = ah;
    } else {
      canvasW = Math.max(div, align(canvasW));
      canvasH = Math.max(div, align(canvasH));
      contentW = Math.min(contentW, canvasW);
      contentH = Math.min(contentH, canvasH);
    }
  }

  return {
    contentWidth: contentW,
    contentHeight: contentH,
    canvasWidth: canvasW,
    canvasHeight: canvasH,
    padX: Math.floor((canvasW - contentW) / 2),
    padY: Math.floor((canvasH - contentH) / 2),
    matchedAspect,
  };
}

/// Computes the live model input frame (crop tile square in `Crop` mode, or adapted/padded/native
/// input frame in `Lock rest` / `Whole` mode) for canvas feedback.
export function computeModelInputFrame(
  model: ImageEditModelOption,
  baseWidth: number,
  baseHeight: number,
  scope: EditScope,
  history: HighlightHistory,
  draftBox: { left: number; top: number; width: number; height: number } | null = null,
  expandPadding: ExpandPadding1000 | null = null,
): ModelInputFrame {
  const maxCrop = maxModelCropSide(model);
  if (scope === "expand" && hasExpandPadding(expandPadding) && baseWidth > 0 && baseHeight > 0) {
    const exp = computeExpandedDimensions(baseWidth, baseHeight, expandPadding);
    const geom = computeAdaptedImageGeometry(exp.outWidth, exp.outHeight, model);
    return {
      kind: "expand",
      left: -exp.padLeft / baseWidth,
      top: -exp.padTop / baseHeight,
      width: exp.outWidth / baseWidth,
      height: exp.outHeight / baseHeight,
      inputWidth: geom.canvasWidth,
      inputHeight: geom.canvasHeight,
      outputWidth: exp.outWidth,
      outputHeight: exp.outHeight,
      badge: `${exp.outWidth} × ${exp.outHeight} outpaint`,
      detail: `Expands ${baseWidth} × ${baseHeight} px to ${exp.outWidth} × ${exp.outHeight} px with ${model.label} while keeping original interior pixels locked.`,
    };
  }

  const boxes = [...collectEditBoxes(history, scope === "crop")];
  if (draftBox && draftBox.width > 0 && draftBox.height > 0) {
    const draft1000 = unitRectToBox1000(draftBox);
    if (draft1000) boxes.push(draft1000);
  }

  if (scope === "crop" && boxes.length > 0 && baseWidth > 0 && baseHeight > 0) {
    const edge = (coord: number, side: number) => Math.floor((coord * side + 499) / 1000);
    let minX = baseWidth, minY = baseHeight, maxX = 0, maxY = 0;
    for (const b of boxes) {
      const x0 = edge(b.xmin, baseWidth);
      const y0 = edge(b.ymin, baseHeight);
      const x1 = Math.max(x0 + 1, edge(b.xmax, baseWidth));
      const y1 = Math.max(y0 + 1, edge(b.ymax, baseHeight));
      if (x0 < minX) minX = x0;
      if (y0 < minY) minY = y0;
      if (x1 > maxX) maxX = x1;
      if (y1 > maxY) maxY = y1;
    }
    const bw = Math.max(1, maxX - minX);
    const bh = Math.max(1, maxY - minY);
    const span = Math.max(bw, bh);
    const padded = span + 2 * Math.ceil(span / 4);
    const available = Math.min(baseWidth, baseHeight, maxCrop, 4096);
    const sortedTiers = [...model.cropTiers].filter(t => t > 0).sort((a, b) => a - b);
    const chooseTier = (minimum: number): number => {
      const clampedMin = Math.max(model.minInputEdge ?? 1, minimum);
      const hit = sortedTiers.find(side => side >= clampedMin && side <= available);
      return hit ?? Math.min(available, Math.max(clampedMin, sortedTiers.at(-1) ?? available));
    };
    const side = span > Math.min(baseWidth, baseHeight)
      ? padded
      : chooseTier(Math.min(padded, available));
    const tileW = Math.min(baseWidth, Math.max(bw, side));
    const tileH = Math.min(baseHeight, Math.max(bh, side));
    const tileX = Math.min(baseWidth - tileW, Math.max(0, minX - Math.floor((tileW - bw) / 2)));
    const tileY = Math.min(baseHeight - tileH, Math.max(0, minY - Math.floor((tileH - bh) / 2)));
    const capped = baseWidth > maxCrop || baseHeight > maxCrop;
    return {
      kind: "crop",
      left: tileX / baseWidth,
      top: tileY / baseHeight,
      width: tileW / baseWidth,
      height: tileH / baseHeight,
      inputWidth: tileW,
      inputHeight: tileH,
      outputWidth: baseWidth,
      outputHeight: baseHeight,
      badge: capped ? `${tileW} × ${tileH} crop · max ${maxCrop}` : `${tileW} × ${tileH} crop`,
      detail: `Sends a ${tileW} × ${tileH} px crop tile to ${model.label} (supports up to ${maxCrop} × ${maxCrop} px) and stitches it back into ${baseWidth} × ${baseHeight} px.`,
    };
  }

  const geom = computeAdaptedImageGeometry(baseWidth, baseHeight, model);
  const outW = scope === "lock" ? baseWidth : geom.contentWidth;
  const outH = scope === "lock" ? baseHeight : geom.contentHeight;
  const singleRefNote = model.maxImages === 1 ? " · 1 ref" : "";

  if (geom.padX > 0 || geom.padY > 0) {
    const ratioTag = geom.matchedAspect ?? "padded";
    return {
      kind: "padded",
      left: -geom.padX / Math.max(1, geom.contentWidth),
      top: -geom.padY / Math.max(1, geom.contentHeight),
      width: geom.canvasWidth / Math.max(1, geom.contentWidth),
      height: geom.canvasHeight / Math.max(1, geom.contentHeight),
      inputWidth: geom.canvasWidth,
      inputHeight: geom.canvasHeight,
      outputWidth: baseWidth,
      outputHeight: baseHeight,
      badge: `${geom.canvasWidth} × ${geom.canvasHeight} input · ${ratioTag}${singleRefNote}`,
      detail: `Adapts ${baseWidth} × ${baseHeight} px into a ${geom.canvasWidth} × ${geom.canvasHeight} px (${ratioTag}) frame for ${model.label}, then crops back to ${baseWidth} × ${baseHeight} px.`,
    };
  }

  if (geom.canvasWidth !== baseWidth || geom.canvasHeight !== baseHeight) {
    const maxPx = model.maxInputPixels ?? DEFAULT_MAX_INPUT_PIXELS;
    const reason = baseWidth * baseHeight > maxPx
      ? `${Math.max(1, Math.round(maxPx / 1_000_000))} MP max`
      : (model.minInputEdge !== null && Math.min(baseWidth, baseHeight) < model.minInputEdge
        ? `min ${model.minInputEdge} px`
        : (model.inputDivisor !== null && model.inputDivisor > 1
          ? `×${model.inputDivisor} aligned`
          : "adapted"));
    return {
      kind: "scaled",
      left: 0,
      top: 0,
      width: 1,
      height: 1,
      inputWidth: geom.canvasWidth,
      inputHeight: geom.canvasHeight,
      outputWidth: outW,
      outputHeight: outH,
      badge: `${geom.canvasWidth} × ${geom.canvasHeight} input · ${reason}${singleRefNote}`,
      detail: scope === "lock"
        ? `Adapts ${baseWidth} × ${baseHeight} px to ${geom.canvasWidth} × ${geom.canvasHeight} px (${reason}) for ${model.label} and composites locked pixels at full ${baseWidth} × ${baseHeight} px.`
        : `Adapts ${baseWidth} × ${baseHeight} px to ${geom.canvasWidth} × ${geom.canvasHeight} px (${reason}) for ${model.label}.`,
    };
  }

  return {
    kind: "native",
    left: 0,
    top: 0,
    width: 1,
    height: 1,
    inputWidth: baseWidth,
    inputHeight: baseHeight,
    outputWidth: baseWidth,
    outputHeight: baseHeight,
    badge: `${baseWidth} × ${baseHeight} px · max crop ${maxCrop}${singleRefNote}`,
    detail: `Sends native ${baseWidth} × ${baseHeight} px to ${model.label}. Crop mode supports square tiles up to ${maxCrop} × ${maxCrop} px.`,
  };
}

export function computeModelCanvasConstraint(
  model: ImageEditModelOption,
  baseSize: { width: number; height: number } | null,
  scope: EditScope,
  history: HighlightHistory,
  expandPadding: ExpandPadding1000 | null = null,
  onExpandPaddingChange: ((next: ExpandPadding1000) => void) | null = null,
): ModelCanvasConstraint | null {
  if (!baseSize || baseSize.width <= 0 || baseSize.height <= 0) return null;
  return {
    model,
    baseWidth: baseSize.width,
    baseHeight: baseSize.height,
    scope,
    cropLimit: computeCropBoxLimit(model, baseSize.width, baseSize.height, scope),
    frame: computeModelInputFrame(model, baseSize.width, baseSize.height, scope, history, null, expandPadding),
    expandPadding,
    onExpandPaddingChange,
  };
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
export type EditResolution = "512" | "1K" | "2K" | "4K" | "1024x1024";

export interface PreparedEditInput {
  readonly resolution: EditResolution | null;
  readonly crop: boolean;
  readonly expandPadding?: ExpandPadding1000 | null;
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
  const boxes = input.lockPixels && hasGuide ? collectEditBoxes(input.history, input.crop) : [];
  const polygons = input.lockPixels && hasGuide && !input.crop ? collectEditPolygons(input.history) : [];
  if (boxes.length + polygons.length > MAX_EDIT_BOXES) {
    throw new RangeError(`Up to ${MAX_EDIT_BOXES} marked boxes can lock pixels (got ${boxes.length + polygons.length}).`);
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
    const shape = isLassoRegion(region) ? "lasso" : "box";
    const boxTag = bounds && !crop ? ` [${bounds.ymin}, ${bounds.xmin}, ${bounds.ymax}, ${bounds.xmax}]` : "";
    const change = region.note.trim() || overall || "apply the requested edit here";
    summaryLines.push(`- ${region.color.label} ${shape}${boxTag}: ${change}`);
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
  if (polygons.length > 0) {
    directives.push(`Lock unmarked pixels outside lassos by passing \`edit_polygons\`: \`${JSON.stringify(polygons)}\`.`);
  }

  return [...summaryLines, directives.join(" ")].filter(line => line.length > 0).join("\n");
}

export interface ImageEditFailureInfo {
  readonly service: string;
  readonly model: string;
  readonly refusal: boolean;
  readonly message: string;
}

export interface StudioImageEditRecord {
  readonly id: string;
  readonly file: PicFile;
  readonly tool_arguments: string;
  readonly tool_output: string;
  readonly created_at_ms: number;
}

export interface EditImageReplyInfo {
  readonly session_id: string;
  readonly file: PicFile | null;
  readonly extra_files?: readonly PicFile[];
  readonly model: string | null;
  readonly cost_usd: string | null;
  readonly failure: ImageEditFailureInfo | null;
  readonly input_tokens?: number | null;
  readonly output_tokens?: number | null;
  readonly total_tokens?: number | null;
  readonly edits?: readonly StudioImageEditRecord[];
}

export function studioEditToPictureEntry(
  edit: StudioImageEditRecord,
  turnIndex: number,
): ChatPictureEntry | null {
  let rawOut: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(edit.tool_output);
    if (isRecord(parsed)) rawOut = { ...parsed };
  } catch { /* Malformed JSON falls back to tool_arguments. */ }

  let rawArgs: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(edit.tool_arguments);
    if (isRecord(parsed)) rawArgs = parsed;
  } catch { /* Optional fallback. */ }

  if (!rawOut.prompt && typeof rawArgs.prompt === "string") rawOut.prompt = rawArgs.prompt;
  if (!rawOut.model && typeof rawArgs.model === "string") rawOut.model = rawArgs.model;
  if (rawOut.crop_edit === undefined && rawArgs.crop_edit === true) rawOut.crop_edit = true;
  if (rawOut.locked_pixels === undefined && rawArgs.locked_pixels === true) rawOut.locked_pixels = true;
  if (!rawOut.size && typeof rawArgs.size === "string") rawOut.size = rawArgs.size;
  if (!rawOut.edit_boxes && Array.isArray(rawArgs.edit_boxes)) rawOut.edit_boxes = rawArgs.edit_boxes;
  if (!rawOut.edit_polygons && Array.isArray(rawArgs.edit_polygons)) rawOut.edit_polygons = rawArgs.edit_polygons;
  if (!rawOut.expand_padding && isRecord(rawArgs.expand_padding)) rawOut.expand_padding = rawArgs.expand_padding;
  if (!rawOut.sources) {
    if (Array.isArray(rawArgs.images)) rawOut.sources = rawArgs.images;
    else if (isRecord(rawArgs.image)) rawOut.sources = [rawArgs.image];
  }

  const meta = parseGeneratedMeta(rawOut);
  if (!meta) return null;
  const firstImg = Array.isArray(rawOut.images) && isRecord(rawOut.images[0]) ? rawOut.images[0] : null;
  const caption = firstImg && typeof firstImg.caption === "string" && firstImg.caption.trim()
    ? firstImg.caption
    : meta.prompt;

  return {
    kind: "generated",
    file: edit.file,
    caption,
    turnIndex,
    prompt: meta.prompt,
    costUsd: meta.costUsd,
    inputTokens: meta.inputTokens,
    outputTokens: meta.outputTokens,
    totalTokens: meta.totalTokens,
    model: meta.model,
    lockedPixels: meta.lockedPixels,
    cropEdit: meta.cropEdit,
    size: meta.size,
    editBoxes: meta.editBoxes,
    editPolygons: meta.editPolygons,
    expandPadding: meta.expandPadding,
    sources: meta.sources,
    sourceFiles: meta.sourceFiles,
  };
}

export const EMPTY_STUDIO_EDITS: readonly StudioImageEditRecord[] = [];

export interface StudioImageEditsState {
  readonly bySession: Readonly<Record<string, readonly StudioImageEditRecord[]>>;
  readonly revision: number;
}

export const studioImageEdits = createStore<StudioImageEditsState>(() => ({
  bySession: {},
  revision: 0,
}));

function mergeStudioEditLists(
  existing: readonly StudioImageEditRecord[],
  incoming: readonly StudioImageEditRecord[],
): readonly StudioImageEditRecord[] {
  if (existing.length === 0 && incoming.length === 0) return EMPTY_STUDIO_EDITS;
  const byFileId = new Map<string, StudioImageEditRecord>();
  for (const item of existing) byFileId.set(item.file.id, item);
  for (const item of incoming) byFileId.set(item.file.id, item);
  const merged = [...byFileId.values()].sort(
    (a, b) => (a.created_at_ms - b.created_at_ms) || a.id.localeCompare(b.id),
  );
  if (
    merged.length === existing.length
    && merged.every((item, idx) => item.id === existing[idx]?.id && item.file.id === existing[idx]?.file.id)
  ) {
    return existing;
  }
  return merged;
}

export function getSessionStudioEdits(sessionId: string | null): readonly StudioImageEditRecord[] {
  if (!sessionId) return EMPTY_STUDIO_EDITS;
  return studioImageEdits.getState().bySession[sessionId] ?? EMPTY_STUDIO_EDITS;
}

export function setSessionStudioEdits(
  sessionId: string,
  incoming: readonly StudioImageEditRecord[],
): void {
  if (!sessionId) return;
  const state = studioImageEdits.getState();
  const prev = state.bySession[sessionId] ?? EMPTY_STUDIO_EDITS;
  const next = mergeStudioEditLists(prev, incoming);
  if (next === prev) return;
  studioImageEdits.setState({
    bySession: {
      ...state.bySession,
      [sessionId]: next,
    },
    revision: state.revision + 1,
  });
}

export function appendSessionStudioEdits(
  sessionId: string,
  added: readonly StudioImageEditRecord[],
): void {
  if (!sessionId || added.length === 0) return;
  setSessionStudioEdits(sessionId, added);
}

// ---------- Concurrent per-photo Studio flights ----------

export interface StudioFlightChip {
  readonly key: string;
  readonly label: string;
  readonly colorStroke: string | null;
  readonly text: string;
}

export interface ActiveStudioFlight {
  readonly requestId: string;
  readonly targetKey: string;
  readonly studioKey: number | null;
  readonly albumSlotIndex: number | null;
  readonly rootKey: string | null;
  readonly photoName: string;
  readonly thumbPic: ViewerPic;
  readonly startedAt: number;
  readonly targetSession: string;
  readonly modelLabel: string;
  readonly scope: EditScope;
  readonly lockedBoxes: readonly { left: number; top: number; width: number; height: number }[];
  readonly lockedPolygons?: readonly (readonly LassoPoint[])[];
  readonly chips: readonly StudioFlightChip[];
  readonly nextBadge: string;
  cancel(): void;
}

export interface StudioFlightOutcome {
  readonly targetKey: string;
  readonly albumSlotIndex: number | null;
  readonly rootKey: string | null;
  readonly completedAt: number;
  readonly badge: string | null;
  readonly error: string | null;
  readonly failure: ImageEditFailureInfo | null;
}

export interface StudioFlightsState {
  readonly flights: Readonly<Record<string, ActiveStudioFlight>>;
  readonly outcomes: Readonly<Record<string, StudioFlightOutcome>>;
}

export const studioFlights = createStore<StudioFlightsState>(() => ({
  flights: {},
  outcomes: {},
}));

export function registerStudioFlight(flight: ActiveStudioFlight): void {
  studioFlights.setState(prev => {
    const nextOutcomes = { ...prev.outcomes };
    delete nextOutcomes[flight.targetKey];
    return {
      flights: {
        ...prev.flights,
        [flight.targetKey]: flight,
      },
      outcomes: nextOutcomes,
    };
  });
}

export function removeStudioFlight(targetKey: string, requestId?: string): void {
  studioFlights.setState(prev => {
    const active = prev.flights[targetKey];
    if (!active || (requestId !== undefined && active.requestId !== requestId)) return prev;
    const nextFlights = { ...prev.flights };
    delete nextFlights[targetKey];
    return {
      ...prev,
      flights: nextFlights,
    };
  });
}

export function finishStudioFlight(
  targetKey: string,
  requestId: string,
  outcome: Omit<StudioFlightOutcome, "targetKey" | "completedAt"> | null,
): void {
  studioFlights.setState(prev => {
    const active = prev.flights[targetKey];
    if (active && active.requestId !== requestId) return prev;
    const nextFlights = { ...prev.flights };
    delete nextFlights[targetKey];
    if (!outcome) {
      return {
        ...prev,
        flights: nextFlights,
      };
    }
    return {
      flights: nextFlights,
      outcomes: {
        ...prev.outcomes,
        [targetKey]: {
          ...outcome,
          targetKey,
          completedAt: Date.now(),
        },
      },
    };
  });
}

export function clearStudioFlightOutcome(targetKey: string): void {
  studioFlights.setState(prev => {
    if (!(targetKey in prev.outcomes)) return prev;
    const nextOutcomes = { ...prev.outcomes };
    delete nextOutcomes[targetKey];
    return {
      ...prev,
      outcomes: nextOutcomes,
    };
  });
}

export interface PreparedDirectEdit {
  readonly userMessage: string;
  readonly modelPrompt: string;
  readonly model: string | null;
  readonly size: string | null;
  readonly editBoxes: readonly EditBox1000[];
  readonly editPolygons: readonly EditPolygon1000[];
  readonly cropEdit: boolean;
  readonly expandPadding: ExpandPadding1000 | null;
}

/// Builds a direct `EditImage` payload: a clean human-readable `userMessage` for the chat bubble,
/// and a positive Set-of-Mark `modelPrompt` sent straight to the image model API.
export function prepareDirectImageEdit(input: PreparedEditInput): PreparedDirectEdit {
  const expandPadding = hasExpandPadding(input.expandPadding ?? null) ? (input.expandPadding ?? null) : null;
  const overall = input.overallNote.trim() || (expandPadding ? DEFAULT_EXPAND_PROMPT : "");
  const brushColors = expandPadding ? [] : distinctBrushColors(input.history.marks);
  const activeRegions = expandPadding ? [] : input.history.regions;
  const totalTargets = activeRegions.length + brushColors.length;
  const filledRegions = activeRegions.filter(
    r => r.note.trim().length > 0 || totalTargets === 1 || overall.length > 0,
  );
  const hasGuide = !expandPadding && (input.history.regions.length > 0 || input.history.marks.length > 0);
  const boxes = !expandPadding && input.lockPixels && hasGuide ? collectEditBoxes(input.history, input.crop) : [];
  const polygons = !expandPadding && input.lockPixels && hasGuide && !input.crop ? collectEditPolygons(input.history) : [];
  if (boxes.length + polygons.length > MAX_EDIT_BOXES) {
    throw new RangeError(`Up to ${MAX_EDIT_BOXES} marked boxes can lock pixels (got ${boxes.length + polygons.length}).`);
  }
  const crop = !expandPadding && input.crop && boxes.length > 0;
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
    const shape = isLassoRegion(region) ? "lasso" : "box";
    const change = region.note.trim() || overall || "apply the requested edit here";
    userLines.push(`- ${region.color.label} ${shape}: ${change}`);
    const loc = bounds && !crop
      ? ` [${bounds.ymin}, ${bounds.xmin}, ${bounds.ymax}, ${bounds.xmax}]`
      : "";
    promptSteps.push(`- Inside the ${region.color.promptWord} ${shape} in image 2${loc}: ${change}`);
  }

  for (const color of brushColors) {
    const note = (input.history.brushNotes[color.id] ?? "").trim();
    const change = note || overall || `edit the ${color.promptWord} highlighted area`;
    userLines.push(`- ${color.label} highlight: ${change}`);
    promptSteps.push(`- Inside the ${color.promptWord} highlight in image 2: ${change}`);
  }

  const modelPrompt = expandPadding
    ? (hasReference
      ? `Extend image 1 outward into the expanded margins (using image 2 as the side-by-side reference image when relevant): ${overall}`
      : `Extend image 1 outward into the expanded margins: ${overall}`)
    : (hasGuide
      ? [
          hasReference
            ? "Use image 1 as the clean base image, image 2 only as a visual location guide showing colored boxes or highlights, and image 3 as the side-by-side reference image (when an instruction refers to image 2, the second image, or the right image as a visual source, take that visual reference from image 3). Do not copy or draw any colored boxes, outlines, or highlights from image 2 into the output."
            : "Use image 1 as the clean base image and image 2 only as a visual location guide showing colored boxes or highlights. Do not copy or draw any colored boxes, outlines, or highlights from image 2 into the output.",
          ...promptSteps,
          "Keep everything outside the marked regions identical to image 1.",
        ].join("\n")
      : (hasReference
        ? `Edit image 1 (using image 2 as the side-by-side reference image when relevant): ${overall}\nKeep all unrequested details, composition, and subjects identical to image 1.`
        : `Edit image 1: ${overall}\nKeep all unrequested details, composition, and subjects identical to image 1.`));

  return {
    userMessage: userLines.join("\n"),
    modelPrompt,
    model: chosenModel,
    size,
    editBoxes: boxes,
    editPolygons: polygons,
    cropEdit: crop,
    expandPadding,
  };
}

export interface RetryColorBox {
  readonly color: RegionColor;
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
  readonly note: string;
}

export interface PreparedVersionRetry {
  readonly parent: ImageIteration;
  readonly userMessage: string;
  readonly modelPrompt: string;
  readonly model: string | null;
  readonly size: string | null;
  readonly editBoxes: readonly EditBox1000[];
  readonly editPolygons: readonly EditPolygon1000[];
  readonly cropEdit: boolean;
  readonly expandPadding: ExpandPadding1000 | null;
  readonly guideBoxes: readonly RetryColorBox[];
  readonly scope: EditScope;
  readonly chips: readonly { key: string; label: string; colorStroke: string | null; text: string }[];
}

export function canRetryIteration(
  group: IterationGroup | null,
  item: ImageIteration | null,
): boolean {
  if (!group || !item || item.parentKey === null || !item.prompt.trim()) return false;
  return group.iterations.some(candidate => candidate.key === item.parentKey);
}

/// Reconstructs an `EditImage` request from an existing version `item` so the user can right-click
/// any generated version (`v1`, `v2`, ...) and retry that exact modification against its parent picture
/// with another model.
export function prepareIterationRetry(
  group: IterationGroup,
  item: ImageIteration,
  chosenModelRaw: string | null,
  parentMentionTag: string | null,
  hasGuideImage: boolean,
): PreparedVersionRetry | null {
  if (item.parentKey === null || !item.prompt.trim()) return null;
  const parent = group.iterations.find(candidate => candidate.key === item.parentKey) ?? null;
  if (!parent) return null;

  const chosenModel = chosenModelRaw?.trim() || null;
  const size = item.size && !chosenModel?.startsWith("fal:")
    ? (chosenModel?.startsWith("openai:") ? "1024x1024" : item.size)
    : null;
  const expandPadding = hasExpandPadding(item.expandPadding) ? item.expandPadding : null;
  const editBoxes = !expandPadding && item.lockedPixels ? item.editBoxes : [];
  const cropEdit = !expandPadding && item.cropEdit && editBoxes.length > 0;
  const editPolygons = !expandPadding && !cropEdit && item.lockedPixels ? item.editPolygons : [];
  const scope: EditScope = expandPadding
    ? "expand"
    : (cropEdit ? "crop" : ((editBoxes.length > 0 || editPolygons.length > 0) ? "lock" : "full"));

  const lines = item.prompt.split("\n").map(line => line.trim()).filter(Boolean);
  const parsedBoxSteps: { color: RegionColor; shape: "box" | "lasso"; box: EditBox1000 | null; note: string }[] = [];
  const parsedBrushSteps: { color: RegionColor; note: string }[] = [];

  for (const line of lines) {
    const boxHit = /^-\s*Inside the\s+([a-z]+)\s+(box|lasso) in image 2(?:\s*\[\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*\])?:\s*(.+)$/i.exec(line);
    if (boxHit) {
      const color = matchRegionColorName(boxHit[1]) ?? REGION_COLORS[0];
      const shape = boxHit[2].toLowerCase() === "lasso" ? "lasso" : "box";
      const box = boxHit[3] !== undefined
        ? parseBox1000({
            ymin: Number(boxHit[3]),
            xmin: Number(boxHit[4]),
            ymax: Number(boxHit[5]),
            xmax: Number(boxHit[6]),
          })
        : null;
      parsedBoxSteps.push({ color, shape, box, note: boxHit[7].trim() });
      continue;
    }
    const brushHit = /^-\s*Inside the\s+([a-z]+)\s+highlight in image 2:\s*(.+)$/i.exec(line);
    if (brushHit) {
      const color = matchRegionColorName(brushHit[1]) ?? REGION_COLORS[3];
      parsedBrushSteps.push({ color, note: brushHit[2].trim() });
    }
  }

  const guideBoxes: RetryColorBox[] = [];
  for (let i = 0; i < parsedBoxSteps.length; i++) {
    const step = parsedBoxSteps[i];
    const resolvedBox = step.box ?? (parsedBoxSteps.length === item.editBoxes.length ? item.editBoxes[i] : null);
    if (!resolvedBox) continue;
    guideBoxes.push({
      color: step.color,
      left: clampUnit(resolvedBox.xmin / 1000),
      top: clampUnit(resolvedBox.ymin / 1000),
      width: clampUnit((resolvedBox.xmax - resolvedBox.xmin) / 1000),
      height: clampUnit((resolvedBox.ymax - resolvedBox.ymin) / 1000),
      note: step.note,
    });
  }

  const userLines: string[] = [];
  if (parentMentionTag) userLines.push(`Edit ${parentMentionTag}`);
  if (parsedBoxSteps.length > 0 || parsedBrushSteps.length > 0) {
    for (const step of parsedBoxSteps) {
      userLines.push(`- ${step.color.label} ${step.shape}: ${step.note}`);
    }
    for (const step of parsedBrushSteps) {
      userLines.push(`- ${step.color.label} highlight: ${step.note}`);
    }
  } else {
    const summary = summarizeEditPrompt(item.prompt).trim();
    if (summary) userLines.push(summary);
  }

  const needsGuide = guideAttachmentPlace(item.prompt) !== null;
  let modelPrompt = item.prompt;
  if (needsGuide && !hasGuideImage) {
    const cleanTasks = [
      ...parsedBoxSteps.map(step => step.note),
      ...parsedBrushSteps.map(step => step.note),
    ].filter(Boolean);
    const fallbackTask = cleanTasks.length > 0
      ? cleanTasks.join("; ")
      : (summarizeEditPrompt(item.prompt).trim() || item.prompt.trim());
    modelPrompt = `Edit image 1: ${fallbackTask}\nKeep all unrequested details, composition, and subjects identical to image 1.`;
  }

  const chips = parsedBoxSteps.length > 0 || parsedBrushSteps.length > 0
    ? [
        ...parsedBoxSteps.map((step, index) => ({
          key: `retry-r:${index}`,
          label: step.color.label,
          colorStroke: step.color.stroke,
          text: step.note,
        })),
        ...parsedBrushSteps.map((step, index) => ({
          key: `retry-b:${index}`,
          label: `${step.color.label} brush`,
          colorStroke: step.color.stroke,
          text: step.note,
        })),
      ]
    : [{
        key: "retry-whole",
        label: item.badge,
        colorStroke: null,
        text: summarizeEditPrompt(item.prompt).trim() || item.prompt.trim(),
      }];

  return {
    parent,
    userMessage: userLines.join("\n"),
    modelPrompt,
    model: chosenModel,
    size,
    editBoxes,
    editPolygons,
    cropEdit,
    expandPadding,
    guideBoxes,
    scope,
    chips,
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

const MARKED_EDIT_LINE_RE = /^-\s+([A-Za-z]+)\s+(?:(?:box|lasso)(?:\s*\[\d{1,4},\s*\d{1,4},\s*\d{1,4},\s*\d{1,4}\])?|highlight):\s*(.+)$/i;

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

export interface StudioAlbumState {
  readonly items: readonly ViewerPic[];
  readonly index: number;
}

export interface ImageStudioSession {
  readonly key: number;
  readonly pictures: ViewerPic[];
  readonly at: number;
  readonly rootKey: string | null;
  readonly attachedAt: number | null;
  readonly attachedUrl: string | null;
  readonly companion: StudioCompanion | null;
  readonly album: StudioAlbumState | null;
  readonly chatSession: string | null;
  readonly pendingRetryKey: string | null;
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
  readonly album?: StudioAlbumState | null;
  readonly chatSession: string | null;
  readonly pendingRetryKey?: string | null;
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
  const album = input.album && input.album.items.length >= 2
    ? {
        items: [...input.album.items],
        index: Math.min(Math.max(0, input.album.index), input.album.items.length - 1),
      }
    : null;
  imageStudio.setState({
    session: {
      key: nextStudioKey++,
      pictures: [...input.pictures],
      at: Math.min(Math.max(0, input.at), input.pictures.length - 1),
      rootKey: input.rootKey ?? null,
      attachedAt: input.attachedAt ?? null,
      attachedUrl: input.attachedUrl ?? null,
      companion: input.companion ?? null,
      album,
      chatSession: input.chatSession,
      pendingRetryKey: input.pendingRetryKey ?? null,
    },
    minimized: false,
  });
  return true;
}

export function selectImageStudioAlbumSlot(input: {
  readonly index: number;
  readonly pictures: readonly ViewerPic[];
  readonly at: number;
  readonly rootKey: string | null;
}): void {
  const current = imageStudio.getState();
  const prevAlbum = current.session?.album;
  if (!current.session || !prevAlbum || input.pictures.length === 0) return;
  const nextIndex = Math.min(Math.max(0, input.index), prevAlbum.items.length - 1);
  imageStudio.setState({
    session: {
      ...current.session,
      pictures: [...input.pictures],
      at: Math.min(Math.max(0, input.at), input.pictures.length - 1),
      rootKey: input.rootKey,
      attachedAt: null,
      attachedUrl: null,
      pendingRetryKey: null,
      album: {
        items: prevAlbum.items,
        index: nextIndex,
      },
    },
  });
}

export function clearImageStudioPendingRetry(): void {
  const current = imageStudio.getState();
  if (!current.session || current.session.pendingRetryKey === null) return;
  imageStudio.setState({
    session: {
      ...current.session,
      pendingRetryKey: null,
    },
  });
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
  const prevAlbum = current.session.album;
  const album = prevAlbum
    ? {
        items: prevAlbum.items.map((item, idx) => (idx === prevAlbum.index ? { file } : item)),
        index: prevAlbum.index,
      }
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
      album,
      chatSession,
    },
  });
}

/// Promotes a specific album slot (or active single image) to `file` when a background edit finishes,
/// without disturbing the currently viewed photo when the user has already switched to another album slot.
export function promoteImageStudioTargetFile(input: {
  readonly studioKey: number | null;
  readonly albumSlotIndex: number | null;
  readonly chatSession: string | null;
  readonly file: PicFile;
}): boolean {
  const current = imageStudio.getState();
  if (!current.session) return false;
  if (input.studioKey !== null && current.session.key !== input.studioKey) return false;

  const prevAlbum = current.session.album;
  if (prevAlbum && input.albumSlotIndex !== null) {
    const slotIdx = input.albumSlotIndex;
    const updatedItems = prevAlbum.items.map((item, idx) => (
      idx === slotIdx && !item.file ? { file: input.file } : item
    ));
    const isViewingSlot = prevAlbum.index === slotIdx;
    if (!isViewingSlot) {
      imageStudio.setState({
        session: {
          ...current.session,
          chatSession: input.chatSession ?? current.session.chatSession,
          album: {
            items: updatedItems,
            index: prevAlbum.index,
          },
        },
      });
      return false;
    }

    const companion = current.session.companion
      ? { picture: current.session.companion.picture, attachedUrl: null }
      : null;
    imageStudio.setState({
      session: {
        ...current.session,
        pictures: [{ file: input.file }],
        at: 0,
        rootKey: null,
        attachedAt: null,
        attachedUrl: null,
        companion,
        album: {
          items: updatedItems,
          index: prevAlbum.index,
        },
        chatSession: input.chatSession ?? current.session.chatSession,
      },
    });
    return true;
  }

  promoteImageStudioToFile(input.chatSession, input.file);
  return true;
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

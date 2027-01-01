// Iteration branch lineage badges, mark & prompt draft reconstruction,
// and persistent localStorage starring and hiding of image versions.
import { useEffect } from "react";
import { createStore, useStore } from "zustand";
import {
  EMPTY_HIGHLIGHTS, HIGHLIGHT_SIZES, MAX_EDIT_BOXES, REGION_COLORS,
  clampUnit, summarizeEditPrompt,
  type ColorRegion, type EditBox1000, type EditScope, type HighlightHistory,
  type HighlightMark, type ImageIteration, type IterationGroup,
  type RegionColor, type RegionColorId,
} from "./image-edits-state.ts";

export const STARRED_VERSIONS_KEY = "thingy.imageEdits.starred";
export const HIDDEN_VERSIONS_KEY = "thingy.imageEdits.hidden";
const MAX_STORED_VERSION_KEYS = 500;
const FALLBACK_BOX_SPAN = 0.24;

export interface ReconstructedIterationDraft {
  readonly history: HighlightHistory;
  readonly wholeNote: string;
  readonly scope: EditScope;
}

/// Returns the parent iteration's badge (such as `"Original"` or `"v1"`) whenever
/// `group.iterations[index]` branched from an earlier version instead of the
/// immediately preceding iteration.
export function branchParentBadge(group: IterationGroup, index: number): string | null {
  if (index < 2 || index >= group.iterations.length) return null;
  const item = group.iterations[index];
  if (!item || item.parentKey === null) return null;

  const previous = group.iterations[index - 1];
  if (previous && item.parentKey === previous.key) return null;

  const parent = group.iterations.find(candidate => candidate.key === item.parentKey) ?? null;
  return parent ? parent.badge : null;
}

function matchRegionColor(raw: string): RegionColor | null {
  const lower = raw.trim().toLowerCase();
  return REGION_COLORS.find(
    color => color.promptWord.toLowerCase() === lower || color.label.toLowerCase() === lower,
  ) ?? null;
}

function parseInlineBox1000(
  yminRaw: string | undefined,
  xminRaw: string | undefined,
  ymaxRaw: string | undefined,
  xmaxRaw: string | undefined,
): EditBox1000 | null {
  if (
    yminRaw === undefined
    || xminRaw === undefined
    || ymaxRaw === undefined
    || xmaxRaw === undefined
  ) {
    return null;
  }
  const ymin = Number(yminRaw);
  const xmin = Number(xminRaw);
  const ymax = Number(ymaxRaw);
  const xmax = Number(xmaxRaw);
  if (
    !Number.isFinite(ymin) || !Number.isFinite(xmin) || !Number.isFinite(ymax) || !Number.isFinite(xmax)
    || ymin < 0 || xmin < 0 || ymin >= ymax || xmin >= xmax || ymax > 1000 || xmax > 1000
  ) {
    return null;
  }
  return {
    ymin: Math.round(ymin),
    xmin: Math.round(xmin),
    ymax: Math.round(ymax),
    xmax: Math.round(xmax),
  };
}

function box1000ToUnitRect(box: EditBox1000): { left: number; top: number; width: number; height: number } {
  return {
    left: clampUnit(box.xmin / 1000),
    top: clampUnit(box.ymin / 1000),
    width: clampUnit((box.xmax - box.xmin) / 1000),
    height: clampUnit((box.ymax - box.ymin) / 1000),
  };
}

function fallbackUnitRect(index: number): { left: number; top: number; width: number; height: number } {
  const offset = (index % 4) * 0.06;
  const left = clampUnit(Math.min(1 - FALLBACK_BOX_SPAN, 0.34 + offset));
  const top = clampUnit(Math.min(1 - FALLBACK_BOX_SPAN, 0.34 + offset));
  return { left, top, width: FALLBACK_BOX_SPAN, height: FALLBACK_BOX_SPAN };
}

function syntheticBrushMark(
  color: RegionColor,
  bounds: { left: number; top: number; width: number; height: number },
): HighlightMark {
  const sizeRatio = HIGHLIGHT_SIZES[1].ratio;
  const pad = sizeRatio * 0.75;
  const midU = clampUnit(bounds.left + bounds.width / 2);
  const midV = clampUnit(bounds.top + bounds.height / 2);
  const u0 = bounds.width > pad * 2 ? clampUnit(bounds.left + pad) : midU;
  const u1 = bounds.width > pad * 2 ? clampUnit(bounds.left + bounds.width - pad) : midU;
  const v0 = bounds.height > pad * 2 ? clampUnit(bounds.top + pad) : midV;
  const v1 = bounds.height > pad * 2 ? clampUnit(bounds.top + bounds.height - pad) : midV;
  return {
    kind: "brush",
    color,
    sizeRatio,
    pressed: false,
    points: [
      [u0, v0, 0.5],
      [(u0 + u1) / 2, (v0 + v1) / 2, 0.5],
      [u1, v1, 0.5],
    ],
  };
}

function extractWholePromptNote(prompt: string): string {
  const lines = prompt.split("\n").map(line => line.trim()).filter(Boolean);
  if (lines.length === 0) return "";

  const isLegacy = /(?:Use image 1|Edit image 1) \(the (?:first attached image|(?:clean )?@picture file_id)\)/i.test(prompt);
  const parts: string[] = [];

  for (const line of lines) {
    if (
      /^Use image 1\b/i.test(line)
      || /^Do not copy or draw any colored boxes\b/i.test(line)
      || /^Keep (?:everything outside the marked regions|all unrequested details)\b/i.test(line)
      || /^Edit image 1 \([^)]*\) with image_gen\b/i.test(line)
      || /^Edit(?:\s+with)?\s+@\S+(?:\s+with\s+@\S+)?$/i.test(line)
    ) {
      continue;
    }

    const editMatch = /^Edit image 1(?:\s*\([^)]*\))?:\s*(.+)$/i.exec(line);
    if (editMatch) {
      parts.push(editMatch[1].trim());
      continue;
    }

    if (isLegacy) {
      const mentionOverall = /^@\S+\s+(.+)$/.exec(line);
      if (mentionOverall) {
        parts.push(mentionOverall[1].trim());
        continue;
      }
    }

    parts.push(line);
  }

  if (parts.length > 0) return parts.join(" ").trim();
  return summarizeEditPrompt(prompt).trim();
}

const DIRECT_BOX_RE = /^-\s*Inside the\s+([a-z]+)\s+(box|lasso) in image 2(?:\s*\[\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*\])?:\s*(.+)$/i;
const LEGACY_BOX_RE = /^-\s*([a-z]+)\s+(box|lasso)(?:\s*\[\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*\])?:\s*(.+)$/i;
const DIRECT_BRUSH_RE = /^-\s*Inside the\s+([a-z]+)\s+highlight in image 2(?:\s*\[\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*,\s*(\d{1,4})\s*\])?:\s*(.+)$/i;
const LEGACY_BRUSH_RE = /^-\s*([a-z]+)\s+highlight:\s*(.+)$/i;

/// Rebuilds an editable canvas draft (`HighlightHistory`, `wholeNote`, and `EditScope`)
/// from a generated or edited version so the user can reload its marks and wording.
export function reconstructIterationDraft(item: ImageIteration): ReconstructedIterationDraft | null {
  const isUserOriginal = item.badge === "Original"
    && item.model === null
    && item.parentKey === null
    && !item.lockedPixels
    && item.editBoxes.length === 0
    && item.editPolygons.length === 0;
  if (isUserOriginal) return null;
  if (!item.prompt.trim() && item.editBoxes.length === 0 && item.editPolygons.length === 0) return null;

  const lines = item.prompt.split("\n").map(line => line.trim()).filter(Boolean);
  const parsedBoxes: { color: RegionColor; shape: "box" | "lasso"; box: EditBox1000 | null; note: string }[] = [];
  const parsedBrushes: { color: RegionColor; box: EditBox1000 | null; note: string }[] = [];

  for (const line of lines) {
    const directBox = DIRECT_BOX_RE.exec(line);
    if (directBox) {
      parsedBoxes.push({
        color: matchRegionColor(directBox[1]) ?? REGION_COLORS[parsedBoxes.length % REGION_COLORS.length],
        shape: directBox[2].toLowerCase() === "lasso" ? "lasso" : "box",
        box: parseInlineBox1000(directBox[3], directBox[4], directBox[5], directBox[6]),
        note: directBox[7].trim(),
      });
      continue;
    }

    const directBrush = DIRECT_BRUSH_RE.exec(line);
    if (directBrush) {
      parsedBrushes.push({
        color: matchRegionColor(directBrush[1]) ?? REGION_COLORS[3],
        box: parseInlineBox1000(directBrush[2], directBrush[3], directBrush[4], directBrush[5]),
        note: directBrush[6].trim(),
      });
      continue;
    }

    const legacyBox = LEGACY_BOX_RE.exec(line);
    if (legacyBox) {
      const color = matchRegionColor(legacyBox[1]);
      if (color) {
        parsedBoxes.push({
          color,
          shape: legacyBox[2].toLowerCase() === "lasso" ? "lasso" : "box",
          box: parseInlineBox1000(legacyBox[3], legacyBox[4], legacyBox[5], legacyBox[6]),
          note: legacyBox[7].trim(),
        });
        continue;
      }
    }

    const legacyBrush = LEGACY_BRUSH_RE.exec(line);
    if (legacyBrush) {
      const color = matchRegionColor(legacyBrush[1]);
      if (color) {
        parsedBrushes.push({
          color,
          box: null,
          note: legacyBrush[2].trim(),
        });
      }
    }
  }

  const markedScope: EditScope = item.cropEdit
    ? "crop"
    : ((item.lockedPixels || item.editBoxes.length > 0 || item.editPolygons.length > 0) ? "lock" : "full");

  if (parsedBoxes.length > 0 || parsedBrushes.length > 0) {
    let lassoIdx = 0;
    let boxIdx = 0;
    const regions: ColorRegion[] = parsedBoxes.slice(0, MAX_EDIT_BOXES).map((step, index) => {
      const poly = step.shape === "lasso" ? (item.editPolygons[lassoIdx++] ?? null) : null;
      const points = poly
        ? poly.points.map(pt => [clampUnit(pt.x / 1000), clampUnit(pt.y / 1000)] as const)
        : null;
      const fallbackSavedBox = step.shape === "box" ? (item.editBoxes[boxIdx++] ?? null) : null;
      const resolvedBox = step.box ?? fallbackSavedBox;
      const rect = points && points.length >= 3
        ? (() => {
            let minU = 1, minV = 1, maxU = 0, maxV = 0;
            for (const [u, v] of points) {
              if (u < minU) minU = u;
              if (v < minV) minV = v;
              if (u > maxU) maxU = u;
              if (v > maxV) maxV = v;
            }
            return { left: minU, top: minV, width: Math.max(0.01, maxU - minU), height: Math.max(0.01, maxV - minV) };
          })()
        : (resolvedBox ? box1000ToUnitRect(resolvedBox) : fallbackUnitRect(index));
      return {
        id: `reuse-${index + 1}`,
        color: step.color,
        ...rect,
        points,
        note: step.note,
      };
    });

    const brushNotes: Partial<Record<RegionColorId, string>> = {};
    const marks: HighlightMark[] = [];
    for (let j = 0; j < parsedBrushes.length; j++) {
      const step = parsedBrushes[j];
      const existing = brushNotes[step.color.id];
      brushNotes[step.color.id] = existing ? `${existing}; ${step.note}` : step.note;
      const fallbackBox = step.box ?? item.editBoxes[parsedBoxes.length + j] ?? null;
      const rect = fallbackBox ? box1000ToUnitRect(fallbackBox) : fallbackUnitRect(regions.length + j);
      marks.push(syntheticBrushMark(step.color, rect));
    }

    return {
      history: {
        regions,
        marks,
        brushNotes,
        past: [],
        future: [],
      },
      wholeNote: "",
      scope: markedScope,
    };
  }

  if (item.editBoxes.length > 0 || item.editPolygons.length > 0) {
    const fallbackNote = extractWholePromptNote(item.prompt);
    const regions: ColorRegion[] = [];

    for (const box of item.editBoxes) {
      if (regions.length >= MAX_EDIT_BOXES) break;
      const index = regions.length;
      regions.push({
        id: `reuse-${index + 1}`,
        color: REGION_COLORS[index % REGION_COLORS.length],
        ...box1000ToUnitRect(box),
        points: null,
        note: index === 0 ? fallbackNote : "",
      });
    }

    for (const poly of item.editPolygons) {
      if (regions.length >= MAX_EDIT_BOXES) break;
      const points = poly.points.map(pt => [clampUnit(pt.x / 1000), clampUnit(pt.y / 1000)] as const);
      if (points.length < 3) continue;
      let minU = 1, minV = 1, maxU = 0, maxV = 0;
      for (const [u, v] of points) {
        if (u < minU) minU = u;
        if (v < minV) minV = v;
        if (u > maxU) maxU = u;
        if (v > maxV) maxV = v;
      }
      const index = regions.length;
      regions.push({
        id: `reuse-${index + 1}`,
        color: REGION_COLORS[index % REGION_COLORS.length],
        left: minU,
        top: minV,
        width: Math.max(0.01, maxU - minU),
        height: Math.max(0.01, maxV - minV),
        points,
        note: index === 0 ? fallbackNote : "",
      });
    }

    if (regions.length > 0) {
      return {
        history: {
          regions,
          marks: [],
          brushNotes: {},
          past: [],
          future: [],
        },
        wholeNote: "",
        scope: item.cropEdit ? "crop" : "lock",
      };
    }
  }

  const wholeNote = extractWholePromptNote(item.prompt);
  if (!wholeNote) return null;

  return {
    history: EMPTY_HIGHLIGHTS,
    wholeNote,
    scope: "full",
  };
}

// ---------- Persistent version starring & hiding ----------

export interface IterationPrefsState {
  readonly starred: ReadonlySet<string>;
  readonly hidden: ReadonlySet<string>;
}

function safeStorage(): Storage | null {
  try {
    const storage = typeof window !== "undefined" ? window.localStorage : globalThis.localStorage;
    if (storage && typeof storage.getItem === "function" && typeof storage.setItem === "function") {
      return storage;
    }
    return null;
  } catch {
    return null;
  }
}

function parseStoredList(raw: string | null): Set<string> {
  if (!raw) return new Set<string>();
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set<string>();
    const items = parsed
      .filter((entry): entry is string => typeof entry === "string" && entry.length > 0)
      .slice(-MAX_STORED_VERSION_KEYS);
    return new Set<string>(items);
  } catch {
    return new Set<string>();
  }
}

function readRawFromStorage(key: string): string | null {
  const storage = safeStorage();
  if (!storage) return null;
  try {
    return storage.getItem(key);
  } catch {
    return null;
  }
}

function writeSetToStorage(key: string, values: ReadonlySet<string>): string {
  const list = [...values].slice(-MAX_STORED_VERSION_KEYS);
  const serialized = JSON.stringify(list);
  const storage = safeStorage();
  if (storage) {
    try {
      storage.setItem(key, serialized);
    } catch {
      /* Storage persistence is optional when unavailable or full. */
    }
  }
  return serialized;
}

let lastStarredRaw: string | null = readRawFromStorage(STARRED_VERSIONS_KEY);
let lastHiddenRaw: string | null = readRawFromStorage(HIDDEN_VERSIONS_KEY);

export const iterationPrefs = createStore<IterationPrefsState>(() => ({
  starred: parseStoredList(lastStarredRaw),
  hidden: parseStoredList(lastHiddenRaw),
}));

const knownGroups = new Map<string, IterationGroup>();

export function registerIterationGroup(group: IterationGroup | null): void {
  if (!group) return;
  knownGroups.set(group.rootKey, group);
}

function findKnownGroupForKey(key: string): IterationGroup | null {
  for (const group of knownGroups.values()) {
    if (group.iterations.some(item => item.key === key)) return group;
  }
  return null;
}

/// Synchronizes `iterationPrefs` if `localStorage` changed externally (e.g. another tab or test setup).
export function syncIterationPrefs(): IterationPrefsState {
  const storage = safeStorage();
  if (!storage) return iterationPrefs.getState();

  const rawStarred = readRawFromStorage(STARRED_VERSIONS_KEY);
  const rawHidden = readRawFromStorage(HIDDEN_VERSIONS_KEY);
  if (rawStarred === lastStarredRaw && rawHidden === lastHiddenRaw) {
    return iterationPrefs.getState();
  }

  lastStarredRaw = rawStarred;
  lastHiddenRaw = rawHidden;
  const next: IterationPrefsState = {
    starred: parseStoredList(rawStarred),
    hidden: parseStoredList(rawHidden),
  };
  iterationPrefs.setState(next);
  return next;
}

function isOriginalIteration(item: ImageIteration): boolean {
  return item.badge === "Original";
}

/// Returns true when `item` in `group` is allowed to be hidden (never `"Original"`
/// and never the sole remaining visible version in `group`).
export function canHideVersion(
  group: IterationGroup,
  item: ImageIteration,
  hidden: ReadonlySet<string>,
): boolean {
  if (isOriginalIteration(item) || hidden.has(item.key)) return false;
  let remainingVisible = 0;
  for (const candidate of group.iterations) {
    if (candidate.key !== item.key && (isOriginalIteration(candidate) || !hidden.has(candidate.key))) {
      remainingVisible++;
    }
  }
  return remainingVisible >= 1;
}

/// Partition of `group.iterations` into visible tabs and hidden version keys,
/// enforcing that `"Original"` and at least one version always stay visible.
export function visibleGroupIterations(
  group: IterationGroup,
  hidden: ReadonlySet<string>,
): {
  readonly visible: readonly { readonly item: ImageIteration; readonly index: number }[];
  readonly hiddenKeys: readonly string[];
} {
  const visible: { readonly item: ImageIteration; readonly index: number }[] = [];
  const hiddenKeys: string[] = [];

  for (let index = 0; index < group.iterations.length; index++) {
    const item = group.iterations[index];
    if (!isOriginalIteration(item) && hidden.has(item.key)) {
      hiddenKeys.push(item.key);
    } else {
      visible.push({ item, index });
    }
  }

  if (visible.length === 0 && group.iterations.length > 0) {
    const fallbackIndex = group.iterations.length - 1;
    const fallbackItem = group.iterations[fallbackIndex];
    return {
      visible: [{ item: fallbackItem, index: fallbackIndex }],
      hiddenKeys: hiddenKeys.filter(key => key !== fallbackItem.key),
    };
  }

  return { visible, hiddenKeys };
}

export function toggleStarVersion(key: string): boolean {
  if (!key) return false;
  const current = syncIterationPrefs();
  const next = new Set<string>(current.starred);
  const nowStarred = !next.has(key);
  if (nowStarred) next.add(key);
  else next.delete(key);

  lastStarredRaw = writeSetToStorage(STARRED_VERSIONS_KEY, next);
  iterationPrefs.setState({ starred: next });
  return nowStarred;
}

export function hideVersion(key: string, group?: IterationGroup | null): boolean {
  if (!key || key === "Original" || key === "draft:0" || key.startsWith("turn:")) {
    return false;
  }
  const current = syncIterationPrefs();
  const resolvedGroup = group ?? findKnownGroupForKey(key);

  if (resolvedGroup) {
    const target = resolvedGroup.iterations.find(item => item.key === key) ?? null;
    if (!target || !canHideVersion(resolvedGroup, target, current.hidden)) {
      return false;
    }
  } else if (current.hidden.has(key)) {
    return false;
  }

  const next = new Set<string>(current.hidden);
  next.add(key);
  lastHiddenRaw = writeSetToStorage(HIDDEN_VERSIONS_KEY, next);
  iterationPrefs.setState({ hidden: next });
  return true;
}

export function unhideGroupVersions(keys: Iterable<string>): void {
  const current = syncIterationPrefs();
  const next = new Set<string>(current.hidden);
  let changed = false;

  for (const key of keys) {
    if (next.delete(key)) changed = true;
  }
  if (!changed) return;

  lastHiddenRaw = writeSetToStorage(HIDDEN_VERSIONS_KEY, next);
  iterationPrefs.setState({ hidden: next });
}

export function useIterationPrefs(group: IterationGroup | null = null) {
  registerIterationGroup(group);
  const starred = useStore(iterationPrefs, state => state.starred);
  const hidden = useStore(iterationPrefs, state => state.hidden);

  useEffect(() => {
    syncIterationPrefs();
    if (typeof window === "undefined") return;
    const onStorage = (event: StorageEvent) => {
      if (event.key === null || event.key === STARRED_VERSIONS_KEY || event.key === HIDDEN_VERSIONS_KEY) {
        syncIterationPrefs();
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  return {
    starred,
    hidden,
    toggleStarVersion,
    hideVersion: (key: string, explicitGroup?: IterationGroup | null) => (
      hideVersion(key, explicitGroup ?? group)
    ),
    unhideGroupVersions,
  };
}

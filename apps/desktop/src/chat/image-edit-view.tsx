// Image iteration strip, before/after comparison, color-box point-to-correct,
// brush highlighting, model picker, and pixel-lock edit bar.
import {
  useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore,
  type KeyboardEvent, type PointerEvent, type RefObject,
} from "react";
import { useStore } from "zustand";
import { panelKind } from "./panel.ts";
import type { ProviderAuthStatus, ServerKeysStatus } from "../settings/models-state.ts";
import { pushLayer } from "../ui/escape.ts";
import { Icon } from "../ui/icons.tsx";
import { commandKey } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { fitSize, type Rect } from "./annotate-state.ts";
import type { AttachmentEdit } from "./panel-state.ts";
import {
  MAX_IMAGES, MAX_PIC_CHARS, MAX_TOTAL_PIC_CHARS, PIC_SIDE, TOTAL_PICS_LIMIT_ERROR,
  attachError, attached, attachPicture, attachedCount, canvasJpeg, drawAttached, picsChars,
  shrinkSource,
} from "./attach.ts";
import { body, focusAsk } from "./chat.ts";
import { chatAsk } from "./chat-shell.tsx";
import {
  CUSTOM_MODEL_PICK, EDIT_RESOLUTIONS, type EditResolution, EMPTY_HIGHLIGHTS, HIGHLIGHT_SIZES,
  MAX_EDIT_BOXES, REGION_COLORS,
  addColorRegion, addHighlightMark, analyzeIterations, availableEditModels,
  brushOutline, clampUnit, clearHighlights, collectEditBoxes, createPointRegion,
  findIterationByKey, findIterationForPic, guideAttachmentPlace, hasAnyAnnotations,
  imageContainBox, nextRegionColor, normalizeUnitBox, parseGeneratedMeta, prepareImageEditPrompt,
  redoHighlight, removeColorRegion, shortModelLabel, undoHighlight, updateColorRegion,
  userPictureKey,
  type ChatPictureEntry, type ColorRegion, type EditMarkTool, type HighlightHistory,
  type HighlightMark, type HighlightPoint, type ImageEditModelOption, type ImageIteration,
  type IterationAnalysis, type IterationGroup, type RegionColor,
} from "./image-edits-state.ts";
import { loadPic, openViewer, type PicRef, type ViewerPic } from "./media.ts";
import { pickPictureMention } from "./mentions.tsx";
import { setAsk } from "./queue.ts";
import { send as sendMessage } from "./runs.ts";
import { peekTranscriptStore, type TurnView } from "./transcript.ts";
import { turnState } from "./turn-state.ts";
import { pictureName } from "./viewer-view.tsx";

const EMPTY_TURNS: readonly TurnView[] = [];
const MIN_DRAG_UNIT = 0.025;
const MIN_RESIZE_UNIT = 0.05;

/// Data URLs of temporary color-marked guide copies sent during this session,
/// hidden from chat bubbles immediately while a turn is still running.
const sentGuideUrls = new Set<string>();

export function isTransientGuidePicture(
  image: PicRef,
  turnIndex: number,
  place: number,
  guideKeys: ReadonlySet<string>,
  turnPromptText: string,
): boolean {
  if ("url" in image && sentGuideUrls.has(image.url)) return true;
  const fileId = "id" in image ? image.id : null;
  if (guideKeys.has(userPictureKey(fileId, turnIndex, place))) return true;
  return place === guideAttachmentPlace(turnPromptText);
}

// ---------- Connected model options cache ----------

const RECENT_MODELS = "thingy.imageEdits.recent";

function recentModels(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT_MODELS) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string").slice(0, 20) : [];
  } catch { return []; }
}

function rememberModel(model: string | null) {
  if (!model) return;
  const ids = [model, ...recentModels().filter(id => id !== model)].slice(0, 20);
  try { localStorage.setItem(RECENT_MODELS, JSON.stringify(ids)); } catch { /* Storage is optional. */ }
}

let fetchingModels: Promise<readonly ImageEditModelOption[]> | null = null;

function loadConnectedEditModels(): Promise<readonly ImageEditModelOption[]> {
  if (fetchingModels) return fetchingModels;

  fetchingModels = Promise.all([
    invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
    invoke<ServerKeysStatus | null>("server_keys").catch(() => null),
  ]).then(([auth, keys]) => {
    const openrouter = auth ? auth.openrouter_connected : null;
    const configured = keys
      ? new Set<string>(keys.keys.filter(entry => entry.configured).map(entry => entry.service))
      : null;
    const list = availableEditModels(openrouter, configured);
    const recent = recentModels();
    const rank = (id: string) => {
      const index = recent.indexOf(id);
      return index < 0 ? recent.length : index;
    };
    fetchingModels = null;
    return [...list].sort((a, b) => rank(a.id) - rank(b.id));
  });

  return fetchingModels;
}

export function useImageEditModels() {
  const [models, setModels] = useState<readonly ImageEditModelOption[]>(
    [],
  );

  useEffect(() => {
    let active = true;
    void loadConnectedEditModels().then(list => {
      if (active) setModels(list);
    });
    return () => { active = false; };
  }, []);

  const recent = useMemo(() => {
    const first = models[0]?.id;
    return first && recentModels().includes(first) ? first : null;
  }, [models]);
  return { models, recent };
}

// ---------- Transcript extraction ----------

/// Extracts chronological user and `image_gen` pictures from `turns`.
export function entriesFromTurns(turns: readonly TurnView[]): ChatPictureEntry[] {
  const entries: ChatPictureEntry[] = [];

  for (let turnIndex = 0; turnIndex < turns.length; turnIndex++) {
    const view = turns[turnIndex];
    const prompt = turnState(view.turn).question ?? "";
    const guidePlace = guideAttachmentPlace(prompt);

    if (view.pictures) {
      for (let i = 0; i < view.pictures.length; i++) {
        const pic = view.pictures[i];
        const isGuide = ("url" in pic && sentGuideUrls.has(pic.url)) || i + 1 === guidePlace;
        if ("id" in pic) {
          entries.push({
            kind: "user",
            fileId: pic.id,
            url: null,
            mime: pic.mime,
            place: i + 1,
            turnIndex,
            prompt,
            isGuideAttachment: isGuide,
          });
        } else {
          const dataMime = /^data:(image\/[a-z0-9.+-]+);base64,/i.exec(pic.url)?.[1] ?? "image/jpeg";
          entries.push({
            kind: "user",
            fileId: null,
            url: pic.url,
            mime: dataMime,
            place: i + 1,
            turnIndex,
            prompt,
            isGuideAttachment: isGuide,
          });
        }
      }
    }

    if (view.sent?.pictures) {
      for (const pic of view.sent.pictures) {
        if (!pic.file) continue;
        const meta = parseGeneratedMeta(pic.generated);
        if (!meta) continue;
        entries.push({
          kind: "generated",
          file: pic.file,
          caption: pic.caption,
          turnIndex,
          prompt: meta.prompt,
          costUsd: meta.costUsd,
          model: meta.model,
          lockedPixels: meta.lockedPixels,
          sources: meta.sources,
        });
      }
    }
  }

  return entries;
}

/// Snapshot of the active chat's image iteration groups.
export function currentIterationGroups(): readonly IterationGroup[] {
  const store = peekTranscriptStore(body());
  if (!store) return [];
  return analyzeIterations(entriesFromTurns(store.getState().turns)).groups;
}

/// Kept pictures in the active chat for the `@` menu, newest first.
export function chatPictureMentionItems(): { id: string; name: string; note: string }[] {
  const groups = currentIterationGroups();
  const seen = new Set<string>();
  const items: { id: string; name: string; note: string }[] = [];

  for (let g = groups.length - 1; g >= 0; g--) {
    const { iterations } = groups[g];
    for (let i = iterations.length - 1; i >= 0; i--) {
      const it = iterations[i];
      if (!it.fileId || seen.has(it.fileId)) continue;
      seen.add(it.fileId);
      const label = it.viewerPic.file?.name ?? it.name;
      const note = iterations.length > 1
        ? `${it.badge} of ${iterations.length}${it.prompt ? ` · ${it.prompt}` : ""}`
        : (it.prompt || "Picture in this chat");
      items.push({ id: it.fileId, name: label, note });
    }
  }

  return items;
}

/// Opens a kept picture from the active chat by `fileId`, loading its iteration history.
export function openChatPicture(fileId: string, editing = false): void {
  const groups = currentIterationGroups();
  const hit = findIterationByKey(groups, `file:${fileId}`);
  if (hit) {
    openViewer(
      hit.group.iterations.map(item => item.viewerPic),
      hit.index,
      { editing, rootKey: hit.group.rootKey },
    );
    return;
  }

  const store = peekTranscriptStore(body());
  if (!store) return;

  for (const view of store.getState().turns) {
    for (const pic of view.sent?.pictures ?? []) {
      if (pic.file?.id === fileId) {
        openViewer([pic], 0, { editing });
        return;
      }
    }
  }
}

/// Opens `pics[at]`, expanding to its full iteration chain when it belongs to one.
/// When `preferLatest` is true on a root image with newer edits, opens the newest version.
export function openPictureWithIterations(
  pics: readonly ViewerPic[],
  at: number,
  editing = false,
  preferLatest = false,
): void {
  const target = pics[at];
  if (!target) return;
  const groups = currentIterationGroups();
  const hit = findIterationForPic(groups, target);

  if (hit && hit.group.iterations.length > 1) {
    const targetIndex = (preferLatest || editing) && hit.index === 0
      ? hit.group.iterations.length - 1
      : hit.index;
    openViewer(
      hit.group.iterations.map(item => item.viewerPic),
      targetIndex,
      { editing, rootKey: hit.group.rootKey },
    );
    return;
  }

  openViewer([...pics], at, { editing, rootKey: hit?.group.rootKey ?? null });
}

/// Reactive subscription to the open chat's turns for live iteration updates.
export function useOpenChatTurns(): readonly TurnView[] {
  const store = peekTranscriptStore(body());
  return useSyncExternalStore(
    onStoreChange => store ? store.subscribe(onStoreChange) : () => {},
    () => store ? store.getState().turns : EMPTY_TURNS,
    () => EMPTY_TURNS,
  );
}

export function useIterationAnalysis(): IterationAnalysis {
  const turns = useOpenChatTurns();
  return useMemo(() => analyzeIterations(entriesFromTurns(turns)), [turns]);
}

export function useIterationGroups(): readonly IterationGroup[] {
  return useIterationAnalysis().groups;
}

export interface LiveIterationView {
  pictures: readonly ViewerPic[];
  at: number;
  group: IterationGroup | null;
  activeIteration: ImageIteration | null;
  compareIteration: ImageIteration | null;
  selectIndex(index: number): void;
  markWaitingForNext(): void;
}

/// Keeps the viewer's picture list synchronized with live `image_gen` iterations.
export function useLiveIterations(
  initialPics: readonly ViewerPic[],
  initialAt: number,
  rootKey: string | null,
  onTurn?: (at: number) => void,
): LiveIterationView {
  const groups = useIterationGroups();
  const initialTarget = initialPics[initialAt] ?? initialPics[0];

  const matchedGroup = useMemo(() => {
    if (rootKey) {
      const byRoot = groups.find(g => g.rootKey === rootKey);
      if (byRoot) return byRoot;
    }

    if (!initialTarget) return null;
    return findIterationForPic(groups, initialTarget)?.group ?? null;
  }, [groups, rootKey, initialTarget]);

  const [selectedKey, setSelectedKey] = useState<string | null>(() => {
    if (!matchedGroup || !initialTarget) return null;
    const hit = findIterationForPic([matchedGroup], initialTarget);
    return hit ? matchedGroup.iterations[hit.index].key : null;
  });
  const [waitingNext, setWaitingNext] = useState(false);
  const prevCount = useRef(matchedGroup?.iterations.length ?? 0);

  useEffect(() => {
    if (!matchedGroup || !initialTarget) return;
    const hit = findIterationForPic([matchedGroup], initialTarget);
    if (hit) setSelectedKey(matchedGroup.iterations[hit.index].key);
  }, [initialAt]);

  useEffect(() => {
    const len = matchedGroup?.iterations.length ?? 0;
    if (matchedGroup && len > prevCount.current && waitingNext) {
      const newest = matchedGroup.iterations[len - 1];
      setSelectedKey(newest.key);
      setWaitingNext(false);
    }

    prevCount.current = len;
  }, [matchedGroup, waitingNext]);

  if (matchedGroup && matchedGroup.iterations.length > 1) {
    const found = selectedKey ? matchedGroup.iterations.findIndex(it => it.key === selectedKey) : -1;
    const index = found >= 0 ? found : matchedGroup.iterations.length - 1;
    const active = matchedGroup.iterations[index] ?? matchedGroup.iterations[0];
    const parent = (active.parentKey
      ? matchedGroup.iterations.find(it => it.key === active.parentKey)
      : null) ?? (index > 0 ? matchedGroup.iterations[index - 1] : null);

    return {
      pictures: matchedGroup.iterations.map(it => it.viewerPic),
      at: index,
      group: matchedGroup,
      activeIteration: active,
      compareIteration: active.step > 0 ? (parent ?? matchedGroup.iterations[0]) : null,
      selectIndex: next => {
        const chosen = matchedGroup.iterations[next];
        if (chosen) {
          setWaitingNext(false);
          setSelectedKey(chosen.key);
        }
      },
      markWaitingForNext: () => setWaitingNext(true),
    };
  }

  const single = matchedGroup?.iterations[0] ?? null;
  return {
    pictures: initialPics,
    at: Math.min(initialAt, Math.max(0, initialPics.length - 1)),
    group: matchedGroup,
    activeIteration: single,
    compareIteration: null,
    selectIndex: next => onTurn?.(next),
    markWaitingForNext: () => setWaitingNext(true),
  };
}

// ---------- Canvas rendering for `image 2` visual guide ----------

function paintRegionBox(
  cx: CanvasRenderingContext2D,
  box: { color: RegionColor; left: number; top: number; width: number; height: number },
  width: number,
  height: number,
): void {
  cx.save();
  const x = box.left * width;
  const y = box.top * height;
  const w = box.width * width;
  const h = box.height * height;
  cx.fillStyle = box.color.fill;
  cx.strokeStyle = box.color.stroke;
  cx.lineWidth = Math.max(3, Math.round(Math.max(width, height) * 0.005));
  cx.beginPath();
  cx.roundRect(x, y, w, h, 4);
  cx.fill();
  cx.stroke();
  cx.restore();
}

function paintMark(
  cx: CanvasRenderingContext2D,
  mark: HighlightMark,
  width: number,
  height: number,
): void {
  if (mark.kind === "box") {
    paintRegionBox(cx, mark, width, height);
    return;
  }

  cx.save();
  const pts = brushOutline(mark, width, height);
  if (pts.length >= 3) {
    cx.beginPath();
    cx.moveTo(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length; i++) {
      const midX = (pts[i - 1][0] + pts[i][0]) / 2;
      const midY = (pts[i - 1][1] + pts[i][1]) / 2;
      cx.quadraticCurveTo(pts[i - 1][0], pts[i - 1][1], midX, midY);
    }

    cx.closePath();
    cx.fillStyle = mark.color.fill;
    cx.strokeStyle = mark.color.stroke;
    cx.lineWidth = Math.max(2, Math.max(width, height) * 0.0025);
    cx.fill();
    cx.stroke();
  }

  cx.restore();
}

function stageImageElement(container: HTMLElement | null): HTMLImageElement | null {
  if (!container) return null;
  return container.querySelector<HTMLImageElement>(".cc-beside-picture img, .vi img, img");
}

/// Renders the colored-outline guide (`image 2`) without digits or UI handles on the pixels.
function renderGuideFromStage(
  container: HTMLElement | null,
  history: HighlightHistory,
): string | null {
  const img = stageImageElement(container);
  if (!img || !img.naturalWidth || !img.naturalHeight) return null;
  const out = fitSize(img.naturalWidth, img.naturalHeight, PIC_SIDE);
  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;

  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, out.width, out.height);

  try {
    cx.drawImage(img, 0, 0, out.width, out.height);
    for (const region of history.regions) paintRegionBox(cx, region, out.width, out.height);
    for (const mark of history.marks) paintMark(cx, mark, out.width, out.height);
    const guide = canvasJpeg(canvas, 0.9);
    return guide.length <= MAX_PIC_CHARS ? guide : null;
  } catch {
    return null;
  }
}

/// Encodes an external stage image within `PIC_SIDE` and `MAX_PIC_CHARS`.
function renderCleanPictureFromStage(container: HTMLElement | null): string | null {
  const img = stageImageElement(container);
  if (!img || !img.naturalWidth || !img.naturalHeight) return null;
  try {
    return shrinkSource(img, img.naturalWidth, img.naturalHeight, 0.9);
  } catch {
    return null;
  }
}

// ---------- Interactive color-box & brush overlay ----------

let nextRegionSeq = 1;

export function ImageHighlightOverlay({
  container,
  history,
  setHistory,
  onFocusRegion,
  onClose,
}: {
  container: RefObject<HTMLDivElement | null>;
  history: HighlightHistory;
  setHistory(next: HighlightHistory | ((prev: HighlightHistory) => HighlightHistory)): void;
  onFocusRegion?: (regionId: string) => void;
  onClose(): void;
}) {
  const layer = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [tool, setTool] = useState<EditMarkTool>("region");
  const [brushColor, setBrushColor] = useState<RegionColor>(REGION_COLORS[3]);
  const [sizeRatio, setSizeRatio] = useState<number>(HIGHLIGHT_SIZES[1].ratio);
  const [imgRect, setImgRect] = useState<Rect | null>(null);
  const [draftMark, setDraftMark] = useState<HighlightMark | null>(null);
  const [draftBox, setDraftBox] = useState<{ color: RegionColor; left: number; top: number; width: number; height: number } | null>(null);

  const activeDrag = useRef<
    | { kind: "brush"; pointer: number; pressed: boolean; points: HighlightPoint[] }
    | { kind: "new-region"; pointer: number; color: RegionColor; start: readonly [number, number] }
    | { kind: "move-region"; pointer: number; id: string; startU: number; startV: number; origLeft: number; origTop: number; width: number; height: number }
    | { kind: "resize-region"; pointer: number; id: string; origLeft: number; origTop: number }
    | null
  >(null);

  const anyMarks = hasAnyAnnotations(history);

  useEffect(() => pushLayer(() => {
    if (anyMarks) setHistory(clearHighlights);
    else onClose();
  }), [anyMarks, onClose, setHistory]);

  useEffect(() => {
    const host = container.current;
    const overlay = layer.current;
    if (!host || !overlay) return;

    let observedImg: HTMLImageElement | null = null;
    const ro = new ResizeObserver(() => measure());
    const syncObservedImg = (next: HTMLImageElement | null) => {
      if (next === observedImg) return;
      if (observedImg) ro.unobserve(observedImg);
      observedImg = next;
      if (observedImg) ro.observe(observedImg);
    };

    const measure = () => {
      const img = stageImageElement(host);
      syncObservedImg(img);
      const layerBox = overlay.getBoundingClientRect();
      if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight || layerBox.width <= 0 || layerBox.height <= 0) {
        setImgRect(null);
        return;
      }

      const box = img.getBoundingClientRect();
      const fitted = imageContainBox(box.width, box.height, img.naturalWidth, img.naturalHeight);
      if (!fitted) {
        setImgRect(null);
        return;
      }

      setImgRect({
        left: box.left - layerBox.left + fitted.left,
        top: box.top - layerBox.top + fitted.top,
        width: fitted.width,
        height: fitted.height,
      });
    };

    measure();
    ro.observe(overlay);
    host.addEventListener("load", measure, true);

    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });

    return () => {
      ro.disconnect();
      mo.disconnect();
      host.removeEventListener("load", measure, true);
    };
  }, [container]);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !imgRect) return;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(imgRect.width * dpr));
    const h = Math.max(1, Math.round(imgRect.height * dpr));
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    const cx = canvas.getContext("2d");
    if (!cx) return;
    cx.setTransform(1, 0, 0, 1, 0, 0);
    cx.clearRect(0, 0, w, h);
    cx.setTransform(dpr, 0, 0, dpr, 0, 0);
    for (const mark of history.marks) paintMark(cx, mark, imgRect.width, imgRect.height);
    if (draftMark) paintMark(cx, draftMark, imgRect.width, imgRect.height);
    if (draftBox && draftBox.width >= MIN_DRAG_UNIT && draftBox.height >= MIN_DRAG_UNIT) {
      paintRegionBox(cx, draftBox, imgRect.width, imgRect.height);
    }
  }, [history.marks, draftMark, draftBox, imgRect]);

  const toUnit = (clientX: number, clientY: number, pressure: number): HighlightPoint | null => {
    const overlay = layer.current;
    if (!overlay || !imgRect || imgRect.width <= 0 || imgRect.height <= 0) return null;
    const base = overlay.getBoundingClientRect();
    const u = clampUnit((clientX - (base.left + imgRect.left)) / imgRect.width);
    const v = clampUnit((clientY - (base.top + imgRect.top)) / imgRect.height);
    return [u, v, pressure];
  };

  const onCanvasDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (event.button !== 0 || activeDrag.current) return;
    const pt = toUnit(event.clientX, event.clientY, event.pressure);
    if (!pt) return;
    event.preventDefault();
    layer.current?.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);

    if (tool === "brush") {
      const pressed = event.pointerType === "pen";
      const points: HighlightPoint[] = [pt];
      activeDrag.current = { kind: "brush", pointer: event.pointerId, pressed, points };
      setDraftMark({ kind: "brush", color: brushColor, sizeRatio, pressed, points });
    } else {
      const color = nextRegionColor(history.regions);
      const start: readonly [number, number] = [pt[0], pt[1]];
      activeDrag.current = { kind: "new-region", pointer: event.pointerId, color, start };
      setDraftBox({ color, left: pt[0], top: pt[1], width: 0, height: 0 });
    }
  };

  const onCanvasMove = (event: PointerEvent<HTMLCanvasElement>) => {
    const drag = activeDrag.current;
    if (!drag || drag.pointer !== event.pointerId) return;

    if (drag.kind === "brush") {
      const coalesced = event.nativeEvent.getCoalescedEvents?.() ?? [];
      const rawEvents = coalesced.length > 0 ? coalesced : [event.nativeEvent];
      for (const step of rawEvents) {
        const pt = toUnit(step.clientX, step.clientY, step.pressure);
        if (pt) drag.points.push(pt);
      }

      setDraftMark({ kind: "brush", color: brushColor, sizeRatio, pressed: drag.pressed, points: [...drag.points] });
    } else if (drag.kind === "new-region") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure);
      if (!pt) return;
      const box = normalizeUnitBox(drag.start, [pt[0], pt[1]]);
      setDraftBox({ color: drag.color, ...box });
    }
  };

  const onCanvasUp = (event: PointerEvent<HTMLCanvasElement>) => {
    const drag = activeDrag.current;
    if (!drag || drag.pointer !== event.pointerId) return;
    activeDrag.current = null;

    if (drag.kind === "brush") {
      if (drag.points.length > 0) {
        const mark: HighlightMark = {
          kind: "brush",
          color: brushColor,
          sizeRatio,
          pressed: drag.pressed,
          points: drag.points,
        };
        setHistory(prev => addHighlightMark(prev, mark));
      }

      setDraftMark(null);
    } else if (drag.kind === "new-region") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure) ?? [drag.start[0], drag.start[1], 0.5];
      const box = normalizeUnitBox(drag.start, [pt[0], pt[1]]);
      const id = `r-${nextRegionSeq++}`;
      const created: ColorRegion = box.width >= MIN_DRAG_UNIT && box.height >= MIN_DRAG_UNIT
        ? { id, color: drag.color, ...box, note: "" }
        : createPointRegion(id, pt[0], pt[1], drag.color);
      setHistory(prev => addColorRegion(prev, created));
      setDraftBox(null);
      onFocusRegion?.(id);
    }
  };

  const onCanvasCancel = (event: PointerEvent<HTMLCanvasElement>) => {
    if (activeDrag.current?.pointer !== event.pointerId) return;
    activeDrag.current = null;
    setDraftMark(null);
    setDraftBox(null);
  };

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!commandKey(event) || event.altKey || event.key.toLowerCase() !== "z") return;
      const overlay = layer.current;
      if (!overlay || overlay.closest("[inert]")) return;
      const target = event.target;
      const note = target instanceof HTMLInputElement && target.classList.contains("cc-iedit-region-input");
      if (note && target.value) return;
      if (!(target instanceof Node && overlay.contains(target)) && !note) return;
      event.preventDefault();
      event.stopPropagation();
      overlay.focus({ preventScroll: true });
      setHistory(event.shiftKey ? redoHighlight : undoHighlight);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [setHistory]);

  return <div
    ref={layer}
    tabIndex={-1}
    className="cc-iedit-layer"
    role="region"
    aria-label="Mark regions on the picture to edit"
  >
    <div className="cc-iedit-tools" onPointerDown={e => e.stopPropagation()}>
      <div className="cc-iedit-group" role="group" aria-label="Edit marking mode">
        <button
          type="button"
          className="cc-iedit-mode"
          aria-label="Point or drag a colored region box"
          title="Click to point or drag a colored region box"
          aria-pressed={tool === "region"}
          onClick={() => setTool("region")}
        ><PinBoxIcon /><span>Point / Box</span></button>
        <button
          type="button"
          className="cc-iedit-mode"
          aria-label="Brush highlight"
          title="Paint over an irregular area"
          aria-pressed={tool === "brush"}
          onClick={() => setTool("brush")}
        ><Icon name="highlight" size={13} /><span>Brush</span></button>
      </div>

      {tool === "brush" && <>
        <span className="cc-iedit-sep" aria-hidden="true" />
        <div className="cc-iedit-group" role="group" aria-label="Brush color">
          {REGION_COLORS.map(swatch => <button
            key={swatch.id}
            type="button"
            className="cc-iedit-swatch"
            aria-label={swatch.label}
            title={swatch.label}
            aria-pressed={brushColor.id === swatch.id}
            onClick={() => setBrushColor(swatch)}
          ><i style={{ background: swatch.stroke }} /></button>)}
        </div>
        <span className="cc-iedit-sep" aria-hidden="true" />
        <div className="cc-iedit-group" role="group" aria-label="Brush size">
          {HIGHLIGHT_SIZES.map(s => <button
            key={s.name}
            type="button"
            className="cc-iedit-btn"
            aria-label={s.name}
            title={s.name}
            aria-pressed={sizeRatio === s.ratio}
            onClick={() => setSizeRatio(s.ratio)}
          ><i className="cc-iedit-dot" style={{ width: s.dot, height: s.dot }} /></button>)}
        </div>
      </>}

      <span className="cc-iedit-sep" aria-hidden="true" />
      <div className="cc-iedit-group" role="group" aria-label="Mark history">
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Undo mark"
          title="Undo"
          disabled={history.past.length === 0}
          onClick={() => setHistory(undoHighlight)}
        ><Icon name="undo" size={14} /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Redo mark"
          title="Redo"
          disabled={history.future.length === 0}
          onClick={() => setHistory(redoHighlight)}
        ><Icon name="redo" size={14} /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Clear marks"
          title="Clear all marks"
          disabled={!anyMarks}
          onClick={() => setHistory(clearHighlights)}
        ><Icon name="remove" size={13} /></button>
      </div>
    </div>

    {imgRect && <canvas
      ref={canvasRef}
      className="cc-iedit-canvas"
      data-owns-touch=""
      aria-label="Highlight canvas"
      style={{
        left: imgRect.left,
        top: imgRect.top,
        width: imgRect.width,
        height: imgRect.height,
      }}
      onPointerDown={onCanvasDown}
      onPointerMove={onCanvasMove}
      onPointerUp={onCanvasUp}
      onPointerCancel={onCanvasCancel}
    />}

    {imgRect && history.regions.map(region => <div
      key={region.id}
      className="cc-iedit-region"
      data-owns-touch=""
      style={{
        left: imgRect.left + region.left * imgRect.width,
        top: imgRect.top + region.top * imgRect.height,
        width: region.width * imgRect.width,
        height: region.height * imgRect.height,
        borderColor: region.color.stroke,
        backgroundColor: region.color.fill,
        pointerEvents: tool === "brush" ? "none" : undefined,
      }}
      onPointerDown={event => {
        if (event.button !== 0 || (event.target as Element).closest("button, .cc-iedit-resize")) return;
        const pt = toUnit(event.clientX, event.clientY, event.pressure);
        if (!pt) return;
        event.preventDefault();
        event.stopPropagation();
        event.currentTarget.setPointerCapture(event.pointerId);
        activeDrag.current = {
          kind: "move-region",
          pointer: event.pointerId,
          id: region.id,
          startU: pt[0],
          startV: pt[1],
          origLeft: region.left,
          origTop: region.top,
          width: region.width,
          height: region.height,
        };
        onFocusRegion?.(region.id);
      }}
      onPointerMove={event => {
        const drag = activeDrag.current;
        if (!drag || drag.pointer !== event.pointerId) return;
        if (drag.kind !== "move-region" && drag.kind !== "resize-region") return;
        if (drag.id !== region.id) return;
        const pt = toUnit(event.clientX, event.clientY, event.pressure);
        if (!pt) return;

        if (drag.kind === "move-region") {
          const nextLeft = clampUnit(Math.min(1 - drag.width, Math.max(0, drag.origLeft + (pt[0] - drag.startU))));
          const nextTop = clampUnit(Math.min(1 - drag.height, Math.max(0, drag.origTop + (pt[1] - drag.startV))));
          setHistory(prev => updateColorRegion(prev, region.id, { left: nextLeft, top: nextTop }));
        } else if (drag.kind === "resize-region") {
          const nextWidth = Math.max(MIN_RESIZE_UNIT, Math.min(1 - drag.origLeft, pt[0] - drag.origLeft));
          const nextHeight = Math.max(MIN_RESIZE_UNIT, Math.min(1 - drag.origTop, pt[1] - drag.origTop));
          setHistory(prev => updateColorRegion(prev, region.id, { width: nextWidth, height: nextHeight }));
        }
      }}
      onPointerUp={event => {
        if (activeDrag.current?.pointer === event.pointerId) activeDrag.current = null;
      }}
      onPointerCancel={event => {
        if (activeDrag.current?.pointer === event.pointerId) activeDrag.current = null;
      }}
    >
      <span className="cc-iedit-region-tag" style={{ background: region.color.stroke }}>
        <span>{region.color.label}</span>
        <button
          type="button"
          aria-label={`Remove ${region.color.label.toLowerCase()} region`}
          onClick={event => {
            event.stopPropagation();
            setHistory(prev => removeColorRegion(prev, region.id));
          }}
        >✕</button>
      </span>
      <span
        className="cc-iedit-resize"
        style={{ borderColor: region.color.stroke }}
        onPointerDown={event => {
          if (event.button !== 0) return;
          event.preventDefault();
          event.stopPropagation();
          const boxEl = event.currentTarget.parentElement;
          boxEl?.setPointerCapture(event.pointerId);
          activeDrag.current = {
            kind: "resize-region",
            pointer: event.pointerId,
            id: region.id,
            origLeft: region.left,
            origTop: region.top,
          };
        }}
      />
    </div>)}

    {!anyMarks && !draftMark && !draftBox && <div className="cc-iedit-hint" role="status">
      Tap or drag to mark an area.
    </div>}
  </div>;
}

// ---------- Multi-modification edit bar + model picker + pixel lock ----------

export function ImageEditBar({
  draft = null,
  attachedAt = null,
  container,
  picture,
  iteration,
  history,
  setHistory,
  focusedRegionId,
  onSent,
  onAdded,
}: {
  container: RefObject<HTMLDivElement | null>;
  picture: ViewerPic;
  draft?: AttachmentEdit | null;
  attachedAt?: number | null;
  iteration: ImageIteration | null;
  history: HighlightHistory;
  setHistory(next: HighlightHistory | ((prev: HighlightHistory) => HighlightHistory)): void;
  focusedRegionId?: string | null;
  onSent(): void;
  onAdded(): void;
}) {
  const { models, recent } = useImageEditModels();
  const [pickedModel, setSelectedModel] = useState<string | null>(null);
  const selectedModel = pickedModel ?? recent ?? "";
  const [customModel, setCustomModel] = useState<string>("");
  const [lockPixels, setLockPixels] = useState(true);
  const [cropRequested, setCropRequested] = useState(false);
  const [resolution, setResolution] = useState<EditResolution | null>(null);
  const draftModel = useStore(panelKind, state => state.imageModel);
  const resolvedModel = selectedModel === CUSTOM_MODEL_PICK
    ? (customModel.trim() || null)
    : (selectedModel || null);
  const modelId = draft ? draftModel : resolvedModel;
  const autoSize = modelId?.startsWith("fal:");
  const squareSize = modelId?.startsWith("openai:");
  const sizes = squareSize ? EDIT_RESOLUTIONS.slice(0, 1) : EDIT_RESOLUTIONS;
  const size = !autoSize && resolution && sizes.includes(resolution) ? resolution : null;
  const [naturalSize, setNaturalSize] = useState<{ width: number; height: number } | null>(null);
  useLayoutEffect(() => {
    const host = container.current;
    if (!host) return;
    const measure = () => {
      const img = stageImageElement(host);
      setNaturalSize(
        img && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0
          ? { width: img.naturalWidth, height: img.naturalHeight }
          : null,
      );
    };
    measure();
    host.addEventListener("load", measure, true);
    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });
    return () => {
      host.removeEventListener("load", measure, true);
      mo.disconnect();
    };
  }, [container, picture]);
  const preservesOriginal = Boolean(iteration?.fileId ?? picture.file?.id)
    || (!picture.file && picture.url.startsWith("data:"));
  const baseSize = useMemo(() => {
    if (!naturalSize) return null;
    return preservesOriginal ? naturalSize : fitSize(naturalSize.width, naturalSize.height, PIC_SIDE);
  }, [naturalSize, preservesOriginal]);
  const dimensions = baseSize ? `${baseSize.width} × ${baseSize.height}` : "";
  const [overallNote, setOverallNote] = useState<string>(() => attachedAt !== null ? (chatAsk.current?.value ?? "") : "");
  const [error, setError] = useState<string | null>(null);
  const overallRef = useRef<HTMLInputElement>(null);
  const regionInputs = useRef<Map<string, HTMLInputElement>>(new Map());

  const hasMarks = hasAnyAnnotations(history);
  const editBoxes = useMemo(() => collectEditBoxes(history), [history]);
  const locked = lockPixels && editBoxes.length > 0;
  const tooManyBoxes = locked && editBoxes.length > MAX_EDIT_BOXES;
  const crop = locked && cropRequested;
  const hasRegionText = history.regions.some(r => r.note.trim().length > 0);
  const canSubmit = overallNote.trim().length > 0 || hasRegionText || history.marks.length > 0;
  const limitError = tooManyBoxes
    ? `Lock unmarked pixels supports up to ${MAX_EDIT_BOXES} marked boxes (${editBoxes.length} marked). Remove ${editBoxes.length - MAX_EDIT_BOXES} or unlock pixels.`
    : null;

  useLayoutEffect(() => {
    if (focusedRegionId) {
      const target = regionInputs.current.get(focusedRegionId);
      if (target) {
        target.focus();
        return;
      }
    }
  }, [focusedRegionId, history.regions.length]);

  useEffect(() => { setError(null); }, [history, lockPixels, overallNote]);

  useLayoutEffect(() => {
    if (!draft) return;
    draft.prepare = (text, model) => {
      if (!text && !hasRegionText && !history.marks.length) {
        setError("Describe what to change in the chat or a marked region.");
        return null;
      }
      if (tooManyBoxes) return null;
      if (hasMarks && attachedCount() >= MAX_IMAGES) {
        setError("Remove an attachment to make room for the guide.");
        return null;
      }
      const guide = hasMarks ? renderGuideFromStage(container.current, history) : null;
      if (hasMarks && !guide) {
        setError("Could not capture the marked regions.");
        return null;
      }
      if (picsChars(attached.pics) + (guide?.length ?? 0) > MAX_TOTAL_PIC_CHARS) {
        setError(TOTAL_PICS_LIMIT_ERROR);
        attachError(TOTAL_PICS_LIMIT_ERROR);
        return null;
      }
      setError(null);
      if (guide) sentGuideUrls.add(guide);
      rememberModel(model);
      return { guide, text: prepareImageEditPrompt({
        mentionTag: null, overallNote: text, history, model, lockPixels: locked, crop, resolution: size,
      }) };
    };
    return () => { draft.prepare = null; };
  }, [draft, container, history, hasMarks, hasRegionText, locked, tooManyBoxes, limitError, crop, size]);

  const commit = (mode: "add" | "send") => {
    if (!canSubmit || tooManyBoxes) return;
    setError(null);

    const fileId = iteration?.fileId ?? picture.file?.id ?? null;
    const targetName = picture.file?.name ?? iteration?.name ?? pictureName(picture);
    const inPlace = attachedAt !== null && fileId === null
      && attachedAt >= 0 && attachedAt < attached.pics.length;
    const neededPics = (fileId === null && !inPlace ? 1 : 0) + (hasMarks ? 1 : 0);

    if (attachedCount() + neededPics > MAX_IMAGES) {
      const msg = `Up to ${MAX_IMAGES} attachments in one message`;
      attachError(msg);
      setError(msg);
      return;
    }

    let cleanUrl: string | null = null;
    if (fileId === null) {
      cleanUrl = !picture.file && picture.url.startsWith("data:")
        ? picture.url
        : renderCleanPictureFromStage(container.current);
      if (!cleanUrl) {
        setError("Wait for the picture to load before editing.");
        return;
      }
    }

    let guideUrl: string | null = null;
    if (hasMarks) {
      guideUrl = renderGuideFromStage(container.current, history);
      if (!guideUrl) {
        setError("Could not capture the marked regions.");
        return;
      }
    }

    const otherPics = inPlace
      ? attached.pics.filter((_, index) => index !== attachedAt)
      : attached.pics;
    if (picsChars(otherPics) + (cleanUrl?.length ?? 0) + (guideUrl?.length ?? 0) > MAX_TOTAL_PIC_CHARS) {
      attachError(TOTAL_PICS_LIMIT_ERROR);
      setError(TOTAL_PICS_LIMIT_ERROR);
      return;
    }

    if (guideUrl) sentGuideUrls.add(guideUrl);

    const mentionTag = fileId !== null ? pickPictureMention(fileId, targetName) : null;
    const formatted = prepareImageEditPrompt({
      mentionTag,
      overallNote,
      history,
      model: resolvedModel,
      lockPixels: locked,
      crop,
      resolution: size,
    });

    if (inPlace && cleanUrl) {
      attached.pics = [cleanUrl, ...(guideUrl ? [guideUrl] : []), ...otherPics];
      drawAttached();
    } else {
      if (cleanUrl && !attachPicture(cleanUrl)) return;
      if (guideUrl && !attachPicture(guideUrl)) return;
    }

    const existing = inPlace ? "" : (chatAsk.current?.value ?? "");
    const combined = [existing, formatted].filter(part => part.trim().length > 0).join("\n\n");

    setOverallNote("");
    setHistory(EMPTY_HIGHLIGHTS);

    if (mode === "send") {
      rememberModel(resolvedModel);
      onSent();
      void sendMessage(combined);
    } else {
      setAsk(combined);
      onAdded();
      focusAsk();
    }
  };

  const onEnterSubmit = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!draft && event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      commit("send");
    }
  };

  const targetBadge = iteration ? iteration.badge : "Picture";

  return <div className="cc-iedit-bar">
    <div className="cc-iedit-meta">
      <span className="cc-iedit-target">{`Editing ${targetBadge}`}</span>

      {!draft && <select
        className="cc-iedit-model"
        aria-label="Image editing model"
        value={selectedModel}
        onChange={e => setSelectedModel(e.currentTarget.value)}
      >
        <option value="">Auto (Default model)</option>
        {models.map(m => <option key={m.id} value={m.id}>{`${m.label} · ${m.service}`}</option>)}
        <option value={CUSTOM_MODEL_PICK}>Custom service:model...</option>
      </select>}

      <label className="cc-iedit-lock">
        {crop ? "Crop resolution" : locked ? "Edit resolution" : "Output resolution"}
        <select className="cc-iedit-model" aria-label="Output resolution"
          disabled={autoSize} value={size ?? ""}
          onChange={event => setResolution(EDIT_RESOLUTIONS.find(item => item === event.currentTarget.value) ?? null)}
        >
          <option value="">{autoSize ? "Model default" : "Auto"}</option>
          {!autoSize && sizes.map(item => <option key={item} value={item}>{squareSize ? "1024 × 1024" : item}</option>)}
        </select>
      </label>

      {hasMarks && <label className="cc-iedit-lock" title="Composite only the marked boxes onto the base image so untouched pixels never drift">
        <input
          type="checkbox"
          checked={lockPixels}
          onChange={e => setLockPixels(e.currentTarget.checked)}
        />
        <span>Lock unmarked pixels</span>
      </label>}

      {locked && <label className="cc-iedit-lock">
        <input type="checkbox" checked={crop} onChange={event => setCropRequested(event.currentTarget.checked)} />
        <span>Edit cropped area only</span>
      </label>}

      {(limitError ?? error) && <span className="cc-iedit-err" role="alert">{limitError ?? error}</span>}
    </div>

    <small className="dmuted">
      {locked
        ? <>
            {crop && "Only the crop goes to the image editor. "}
            {dimensions ? `Output stays ${dimensions} px.` : "Output stays at the base size."}
            {` ${editBoxes.length}/${MAX_EDIT_BOXES} boxes.`}
            {history.marks.length > 0 && " Brush edits use bounding boxes."}
          </>
        : <>
            {dimensions ? `Base ${dimensions} px · ` : ""}
            {hasMarks
              ? `Unmarked pixels unlocked${size ? ` (${squareSize ? "1024 × 1024" : size} output)` : ""}.`
              : `Up to ${MAX_EDIT_BOXES} locked boxes.`}
          </>}
    </small>

    {selectedModel === CUSTOM_MODEL_PICK && <input
      type="text"
      className="cc-iedit-custom-model"
      aria-label="Custom service:model ID"
      placeholder="e.g. fal:alibaba/qwen-image-3.5/edit"
      value={customModel}
      onChange={e => setCustomModel(e.currentTarget.value)}
      onKeyDown={onEnterSubmit}
    />}

    {history.regions.length > 0 && <div className="cc-iedit-regions" role="list" aria-label="Marked region edits">
      {history.regions.map(region => <div key={region.id} className="cc-iedit-region-row" role="listitem">
        <span className="cc-iedit-color-chip" style={{ background: region.color.stroke }}>{region.color.label}</span>
        <input
          ref={el => {
            if (el) regionInputs.current.set(region.id, el);
            else regionInputs.current.delete(region.id);
          }}
          type="text"
          className="cc-iedit-region-input"
          aria-label={`${region.color.label} box modification`}
          placeholder={`What should change inside the ${region.color.label.toLowerCase()} box?`}
          value={region.note}
          onChange={e => {
            const val = e.currentTarget.value;
            setHistory(prev => updateColorRegion(prev, region.id, { note: val }));
          }}
          onKeyDown={onEnterSubmit}
        />
        <button
          type="button"
          className="cc-iedit-region-del"
          aria-label={`Remove ${region.color.label.toLowerCase()} box`}
          title="Remove region"
          onClick={() => setHistory(prev => removeColorRegion(prev, region.id))}
        >✕</button>
      </div>)}
    </div>}

    {!draft && <div className="cc-iedit-row">
      <input
        ref={overallRef}
        type="text"
        className="cc-iedit-input"
        aria-label="Describe image modification"
        placeholder={history.regions.length > 0
          ? "Optional overall note (or add more points on the picture)..."
          : (history.marks.length > 0 ? "What should change in the highlighted area?" : "Describe what to change, or click the picture to point...")}
        value={overallNote}
        onChange={e => setOverallNote(e.currentTarget.value)}
        onKeyDown={onEnterSubmit}
      />
      <button type="button" className="dbtn" disabled={!canSubmit || tooManyBoxes} onClick={() => commit("add")}>Add</button>
      <button type="button" className="dbtn pri" disabled={!canSubmit || tooManyBoxes} onClick={() => commit("send")}>Apply edit</button>
    </div>}
  </div>;
}

// ---------- Iterations filmstrip & comparison ----------

export function IterationsStrip({
  group,
  at,
  comparing,
  setComparing,
  compareTarget,
  onSelect,
}: {
  group: IterationGroup;
  at: number;
  comparing: boolean;
  setComparing(on: boolean): void;
  compareTarget: ImageIteration | null;
  onSelect(index: number): void;
}) {
  const active = group.iterations[at] ?? group.iterations[0];
  const modelLabel = shortModelLabel(active.model);

  return <div className="cc-iters" aria-label="Image iterations">
    <div className="cc-iters-info">
      <span className="cc-iters-prompt" title={active.prompt || active.name}>
        <b>{active.badge}</b>
        {active.lockedPixels ? " · Locked pixels" : ""}
        {active.prompt ? ` · ${firstSummaryLine(active.prompt)}` : ` · ${active.name}`}
      </span>
      <span className="cc-iters-right">
        {modelLabel && <small className="cc-iters-model">{modelLabel}</small>}
        {active.costUsd !== null ? <small>${active.costUsd}</small> : active.model && <small>Cost unavailable</small>}
        {compareTarget && <button
          type="button"
          className="dbtn cc-iters-cmp"
          aria-pressed={comparing}
          title={`Compare with ${compareTarget.badge}`}
          onClick={() => setComparing(!comparing)}
        >{comparing ? `Showing ${compareTarget.badge}` : `Compare ${compareTarget.badge}`}</button>}
      </span>
    </div>
    <div className="cc-iters-track" role="tablist" aria-label="Versions">
      {group.iterations.map((item, index) => <IterationTile
        key={item.key}
        item={item}
        active={index === at}
        onClick={() => onSelect(index)}
      />)}
    </div>
  </div>;
}

function firstSummaryLine(prompt: string): string {
  const line = prompt.split("\n")[0] ?? prompt;
  return line.replace(/^Use image 1.*/i, "").trim() || line;
}

function IterationTile({
  item,
  active,
  onClick,
}: {
  item: ImageIteration;
  active: boolean;
  onClick(): void;
}) {
  const file = item.viewerPic.file;
  const [src, setSrc] = useState<string | null>(file ? null : item.viewerPic.url);

  useEffect(() => {
    if (!file) {
      setSrc(item.viewerPic.url);
      return;
    }

    let alive = true;
    void loadPic(file.id, file.mime).then(url => {
      if (alive) setSrc(url);
    });
    return () => { alive = false; };
  }, [file?.id, file?.mime, file ? "" : item.viewerPic.url]);

  return <button
    type="button"
    role="tab"
    aria-selected={active}
    className={`cc-iter-tile${active ? " active" : ""}`}
    title={item.prompt ? `${item.badge}: ${firstSummaryLine(item.prompt)}` : item.badge}
    onClick={onClick}
  >
    {src ? <img src={src} alt={item.badge} /> : <span className="cc-iter-wait" />}
    <span className="cc-iter-badge">{item.badge}{item.costUsd !== null && ` · $${item.costUsd}`}</span>
  </button>;
}

function PinBoxIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="3" width="18" height="18" rx="3" strokeDasharray="4 2" />
    <circle cx="12" cy="12" r="3" />
  </svg>;
}
